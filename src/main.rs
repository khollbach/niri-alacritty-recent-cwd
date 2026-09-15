use std::{env, fs, path::PathBuf, process::Command};

use anyhow::{Context, Error, Result, bail, ensure};
use clap::Parser;
use niri_ipc::{Request, Response, Timestamp, Window, Workspace, socket::Socket};

/// Get the CWD of the most recently focused Alacritty window, in niri
#[derive(Parser)]
struct Args {
    /// Ignore hidden workspaces, and prefer windows in the current workspace
    #[arg(long)]
    visible_workspaces_only: bool,
}

fn main() {
    let args = Args::parse();

    let cwd = if args.visible_workspaces_only {
        cwd_vis_ws_only()
    } else {
        cwd()
    };

    let cwd = match cwd {
        Ok(cwd) => cwd,
        Err(e) => {
            eprintln!("{e}");
            fallback()
        }
    };

    println!("{}", cwd.display());
}

fn cwd() -> Result<PathBuf> {
    let windows = windows()?;

    let w = windows
        .iter()
        .filter(|w| w.app_id.as_ref().map(String::as_str) == Some("Alacritty"))
        .max_by_key(|w| ts_sort_key(w.focus_timestamp))
        .context("no Alacritty windows")?;

    window_cwd(w)
}

fn cwd_vis_ws_only() -> Result<PathBuf> {
    let windows = windows()?;
    let workspaces = workspaces()?;

    // This is the _current_ ws.
    let focused_ws = workspaces
        .iter()
        .find(|ws| ws.is_focused)
        .context("no focused ws")?
        .id;

    // These are the visible ws's.
    let active_wss: Vec<_> = workspaces
        .iter()
        .filter(|ws| ws.is_active)
        .map(|ws| ws.id)
        .collect();

    let w = windows
        .iter()
        // It should be on a visible workspace.
        .filter(|w| {
            w.app_id.as_ref().map(String::as_str) == Some("Alacritty")
                && w.workspace_id.is_some_and(|id| active_wss.contains(&id))
        })
        // And we should prefer ones on the current ws.
        .max_by_key(|w| {
            (
                w.workspace_id == Some(focused_ws),
                ts_sort_key(w.focus_timestamp),
            )
        })
        .context("no Alacritty window found on visible workspaces")?;

    window_cwd(w)
}

fn ts_sort_key(ts: Option<Timestamp>) -> Option<(u64, u32)> {
    ts.map(|Timestamp { secs, nanos }| (secs, nanos))
}

fn windows() -> Result<Vec<Window>> {
    let response = Socket::connect()?
        .send(Request::Windows)?
        .map_err(Error::msg)?;
    let Response::Windows(windows) = response else {
        bail!("expected Response::Windows, got {response:?}");
    };
    Ok(windows)
}

fn workspaces() -> Result<Vec<Workspace>> {
    let response = Socket::connect()?
        .send(Request::Workspaces)?
        .map_err(Error::msg)?;
    let Response::Workspaces(ws) = response else {
        bail!("expected Response::Workspaces, got {response:?}");
    };
    Ok(ws)
}

fn window_cwd(window: &Window) -> Result<PathBuf> {
    let pid = window.pid.context("no pid")?;

    let pgrep = Command::new("pgrep")
        .args(["--newest", "--parent", &format!("{pid}")])
        .output()?;
    ensure!(pgrep.status.success());
    let child_pid: i32 = String::from_utf8(pgrep.stdout)?.trim().parse()?;

    let cwd = fs::read_link(format!("/proc/{child_pid}/cwd"))?;
    Ok(cwd)
}

fn fallback() -> PathBuf {
    eprintln!("Falling back to home directory");
    if let Some(path) = env::home_dir() {
        return path;
    };
    eprintln!("Falling back to /");
    "/".into()
}
