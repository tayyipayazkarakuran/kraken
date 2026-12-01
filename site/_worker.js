const REPO = 'tayyipayazkarakuran/kraken';
const FALLBACK_VERSION = 'v0.2.1';
const FALLBACK_FILE = 'Kraken-0.2.1-win64.zip';
const FALLBACK_SIZE = 5411747;
const FALLBACK_URL = `https://github.com/${REPO}/releases/download/${FALLBACK_VERSION}/${FALLBACK_FILE}`;

const LEGACY_REDIRECTS = new Set([
  '/satin-al',
  '/satin-al.html',
  '/hesap',
  '/hesap.html',
  '/yonetim',
  '/yonetim.html',
]);

const CACHE_KEY = 'https://kraken.internal/release-v1';

async function latestRelease(ctx) {
  const fallback = {
    version: FALLBACK_VERSION,
    size: FALLBACK_SIZE,
    filename: FALLBACK_FILE,
    url: FALLBACK_URL,
  };

  const cache = caches.default;
  const cached = await cache.match(CACHE_KEY);
  if (cached) {
    try {
      return await cached.json();
    } catch {}
  }

  try {
    const res = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, {
      headers: {
        Accept: 'application/vnd.github+json',
        'User-Agent': 'kraken-pages',
      },
    });
    if (!res.ok) return fallback;
    const data = await res.json();
    const asset = Array.isArray(data.assets)
      ? data.assets.find((item) => typeof item.name === 'string' && item.name.endsWith('.zip'))
      : null;
    if (!asset || !asset.browser_download_url) return fallback;

    const release = {
      version: data.tag_name || FALLBACK_VERSION,
      size: typeof asset.size === 'number' && asset.size > 0 ? asset.size : FALLBACK_SIZE,
      filename: asset.name || FALLBACK_FILE,
      url: asset.browser_download_url,
    };

    ctx.waitUntil(
      cache.put(
        CACHE_KEY,
        new Response(JSON.stringify(release), {
          headers: {
            'Content-Type': 'application/json; charset=utf-8',
            'Cache-Control': 'public, max-age=300',
          },
        })
      )
    );
    return release;
  } catch {
    return fallback;
  }
}

export default {
  async fetch(request, env, ctx) {
    const url = new URL(request.url);
    const { pathname } = url;

    if (LEGACY_REDIRECTS.has(pathname)) {
      return Response.redirect(new URL('/', url).toString(), 301);
    }

    if (pathname === '/go/src' || pathname === '/go/releases') {
      const target =
        pathname === '/go/releases'
          ? `https://github.com/${REPO}/releases`
          : `https://github.com/${REPO}`;
      return new Response(null, {
        status: 302,
        headers: {
          Location: target,
          'X-Robots-Tag': 'noindex, nofollow, nosnippet',
          'Cache-Control': 'no-store',
        },
      });
    }

    if (pathname === '/api/release') {
      const release = await latestRelease(ctx);
      return new Response(
        JSON.stringify({
          version: release.version,
          size: release.size,
          filename: release.filename,
        }),
        {
          headers: {
            'Content-Type': 'application/json; charset=utf-8',
            'Cache-Control': 'public, max-age=300',
            'X-Robots-Tag': 'noindex, nofollow',
          },
        }
      );
    }

    if (pathname === '/dl') {
      const release = await latestRelease(ctx);
      const upstream = await fetch(release.url, {
        method: request.method === 'HEAD' ? 'HEAD' : 'GET',
        redirect: 'follow',
        headers: { 'User-Agent': 'kraken-pages' },
      });
      if (!upstream.ok) {
        return new Response('İndirme kaynağına ulaşılamadı.', { status: 502 });
      }

      const headers = new Headers();
      headers.set('Content-Type', 'application/zip');
      headers.set('Content-Disposition', `attachment; filename="${release.filename}"`);
      const len = upstream.headers.get('Content-Length');
      if (len) headers.set('Content-Length', len);
      headers.set('Cache-Control', 'public, max-age=300');
      headers.set('X-Robots-Tag', 'noindex, nofollow');

      if (request.method === 'HEAD') {
        if (upstream.body) await upstream.body.cancel();
        return new Response(null, { status: 200, headers });
      }
      return new Response(upstream.body, { status: 200, headers });
    }

    return env.ASSETS.fetch(request);
  },
};
