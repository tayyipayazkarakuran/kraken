use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const APP_TARGET: &str = "x86_64-pc-windows-msvc";
const AGENT_TARGET: &str = "i686-pc-windows-msvc";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn cargo(args: &[&str]) -> Result<(), String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    println!("> cargo {}", args.join(" "));
    let status = Command::new(cargo)
        .args(args)
        .current_dir(root())
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo {} failed with {status}", args.join(" ")))
    }
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::copy(from, to).is_ok() {
        return Ok(());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let aside = to.with_extension(format!("{stamp}.old"));
    std::fs::rename(to, &aside).map_err(|e| format!("move locked {} aside: {e}", to.display()))?;
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| format!("copy {} -> {}: {e}", from.display(), to.display()))
}

/// One file: the 32-bit agent and injector are built first and embedded in
/// kraken.exe (see kraken-app/build.rs).
fn dist() -> Result<PathBuf, String> {
    cargo(&[
        "build",
        "--release",
        "--package",
        "kraken-agent",
        "--package",
        "kraken-injector",
        "--target",
        AGENT_TARGET,
    ])?;
    let target = root().join("target");
    let agent = target.join(AGENT_TARGET).join("release");
    // SAFETY: xtask is single-threaded; the variable is read by the child cargo.
    unsafe { std::env::set_var("KRAKEN_EMBED_DIR", &agent) };
    let built = cargo(&[
        "build",
        "--release",
        "--package",
        "kraken-app",
        "--target",
        APP_TARGET,
    ]);
    unsafe { std::env::remove_var("KRAKEN_EMBED_DIR") };
    built?;
    let app = target.join(APP_TARGET).join("release");
    let out = root().join("dist").join("Kraken");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    copy(&app.join("kraken.exe"), &out.join("kraken.exe"))?;
    // Leftovers of the three-file layout would shadow nothing but confuse.
    for old in ["kraken-agent.dll", "kraken-injector.exe"] {
        let _ = std::fs::remove_file(out.join(old));
    }
    Ok(out)
}

fn check() -> Result<(), String> {
    cargo(&["fmt", "--all", "--check"])?;
    cargo(&["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"])?;
    cargo(&["test", "--workspace"])?;
    cargo(&[
        "clippy",
        "--package",
        "kraken-agent",
        "--package",
        "kraken-injector",
        "--target",
        AGENT_TARGET,
        "--",
        "-D",
        "warnings",
    ])
}

fn unload(pid: u32) {
    let (down, up) = kraken_proto::pipe_names(pid);
    let Ok(mut writer) = std::fs::OpenOptions::new().write(true).open(&down) else {
        println!("no agent pipe for {pid}");
        return;
    };
    let reader = (0..60).find_map(|_| {
        std::fs::OpenOptions::new().read(true).open(&up).ok().or_else(|| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            None
        })
    });
    let sent = kraken_proto::write_frame(&mut writer, &kraken_proto::AppMessage::Unload).is_ok();
    println!("unload sent: {sent}");
    std::thread::sleep(std::time::Duration::from_millis(200));
    drop(reader);
    drop(writer);
    std::thread::sleep(std::time::Duration::from_secs(2));
}

fn reload(pid: &str) -> Result<(), String> {
    let pid: u32 = pid.parse().map_err(|_| format!("bad pid {pid}"))?;
    cargo(&[
        "build",
        "--release",
        "--package",
        "kraken-agent",
        "--package",
        "kraken-injector",
        "--target",
        AGENT_TARGET,
    ])?;
    let built = root().join("target").join(AGENT_TARGET).join("release");
    let local = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?;
    let agents = PathBuf::from(local).join("Kraken").join("agents");
    std::fs::create_dir_all(&agents).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let dll = agents.join(format!("kraken-agent-{stamp}.dll"));
    copy(&built.join("kraken_agent.dll"), &dll)?;
    unload(pid);
    let status = Command::new(built.join("kraken-injector.exe"))
        .arg(pid.to_string())
        .arg(&dll)
        .arg("--force")
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("injector failed with {status}"))
    }
}

fn main() -> ExitCode {
    let task = std::env::args().nth(1);
    let result = match task.as_deref() {
        Some("dist") => dist().map(|out| println!("dist ready: {}", out.display())),
        Some("check") => check(),
        Some("unload") => match std::env::args().nth(2).and_then(|p| p.parse::<u32>().ok()) {
            // Every agent copy in the game answers on the same pipe name: unload
            // until none is left.
            Some(pid) => {
                for _ in 0..4 {
                    unload(pid);
                }
                Ok(())
            }
            None => Err("usage: cargo xtask unload <pid>".into()),
        },
        Some("reload") => match std::env::args().nth(2) {
            Some(pid) => reload(&pid),
            None => Err("usage: cargo xtask reload <pid>".into()),
        },
        _ => Err("usage: cargo xtask <dist|check|reload <pid>>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
