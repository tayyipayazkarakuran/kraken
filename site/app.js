'use strict';

const slides = [...document.querySelectorAll('.slide')];
const hero = document.querySelector('.hero');
const pauseButton = document.querySelector('#pause-slider');
const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');
let activeSlide = 0;
let manualPause = reducedMotion.matches;
let pointerInside = false;
let focusInside = false;
let heroVisible = true;
let timer;

function scheduleSlider() {
  clearInterval(timer);
  pauseButton.classList.toggle('slider-paused', manualPause);
  pauseButton.setAttribute(
    'aria-label',
    manualPause ? 'Slayt gösterisini başlat' : 'Slayt gösterisini duraklat'
  );
  if (!manualPause && !pointerInside && !focusInside && heroVisible && !document.hidden) {
    timer = setInterval(() => showSlide(activeSlide + 1), 7000);
  }
}

function showSlide(index) {
  activeSlide = (index + slides.length) % slides.length;
  slides.forEach((slide, i) => {
    const active = i === activeSlide;
    slide.classList.toggle('is-active', active);
    slide.inert = !active;
    slide.setAttribute('aria-hidden', String(!active));
  });
}

function advance(direction) {
  showSlide(activeSlide + direction);
  scheduleSlider();
}

document.querySelector('#previous-slide').addEventListener('click', () => advance(-1));
document.querySelector('#next-slide').addEventListener('click', () => advance(1));
pauseButton.addEventListener('click', () => {
  manualPause = !manualPause;
  scheduleSlider();
});
hero.addEventListener('mouseenter', () => {
  pointerInside = true;
  scheduleSlider();
});
hero.addEventListener('mouseleave', () => {
  pointerInside = false;
  scheduleSlider();
});
hero.addEventListener('focusin', () => {
  focusInside = true;
  scheduleSlider();
});
hero.addEventListener('focusout', (event) => {
  if (!hero.contains(event.relatedTarget)) {
    focusInside = false;
    scheduleSlider();
  }
});
hero.addEventListener('keydown', (event) => {
  if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
    event.preventDefault();
    advance(event.key === 'ArrowRight' ? 1 : -1);
  }
});

let touchStart;
hero.addEventListener(
  'touchstart',
  (event) => {
    touchStart = {
      x: event.changedTouches[0].clientX,
      y: event.changedTouches[0].clientY,
    };
  },
  { passive: true }
);
hero.addEventListener(
  'touchend',
  (event) => {
    if (!touchStart) return;
    const dx = event.changedTouches[0].clientX - touchStart.x;
    const dy = event.changedTouches[0].clientY - touchStart.y;
    if (Math.abs(dx) > 60 && Math.abs(dx) > Math.abs(dy) * 1.5) {
      advance(dx < 0 ? 1 : -1);
    }
    touchStart = null;
  },
  { passive: true }
);

document.addEventListener('visibilitychange', scheduleSlider);
reducedMotion.addEventListener('change', (event) => {
  manualPause = event.matches;
  scheduleSlider();
});
new IntersectionObserver(
  ([entry]) => {
    heroVisible = entry.isIntersecting;
    scheduleSlider();
  },
  { threshold: 0.2 }
).observe(hero);
scheduleSlider();

const menuButton = document.querySelector('.menu-toggle');
const navigation = document.querySelector('#navigation');

function closeMenu() {
  navigation.classList.remove('is-open');
  menuButton.setAttribute('aria-expanded', 'false');
  menuButton.setAttribute('aria-label', 'Menüyü aç');
}

menuButton.addEventListener('click', () => {
  const open = menuButton.getAttribute('aria-expanded') !== 'true';
  navigation.classList.toggle('is-open', open);
  menuButton.setAttribute('aria-expanded', String(open));
  menuButton.setAttribute('aria-label', open ? 'Menüyü kapat' : 'Menüyü aç');
});

navigation.querySelectorAll('a').forEach((link) =>
  link.addEventListener('click', () => {
    navigation.querySelectorAll('a').forEach((item) => item.classList.toggle('active', item === link));
    closeMenu();
  })
);

document.addEventListener('keydown', (event) => {
  if (event.key === 'Escape') {
    closeMenu();
    menuButton.focus();
  }
});

document.addEventListener('click', (event) => {
  if (!event.target.closest('.site-header')) closeMenu();
});

document.querySelector('#year').textContent = new Date().getFullYear();

const releaseVersion = document.querySelector('#release-version');
const packageSize = document.querySelector('#package-size');

if (releaseVersion || packageSize) {
  fetch('/api/release')
    .then((response) => (response.ok ? response.json() : Promise.reject()))
    .then((release) => {
      if (releaseVersion && release.version) {
        releaseVersion.textContent = release.version;
      }
      if (packageSize && typeof release.size === 'number' && release.size > 0) {
        packageSize.textContent = (release.size / (1024 * 1024)).toFixed(1) + ' MB';
      }
    })
    .catch(() => {});
}
