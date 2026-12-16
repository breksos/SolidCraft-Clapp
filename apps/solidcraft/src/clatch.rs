//! SolidCraft as a clapp: started by the Clatch launcher (`solidcraft app`), beside the person's
//! agent.
//!
//! The launcher's control pipe tells the app when to end, and carries to the agent what the person
//! does in the window (`solidcraft_ui_egui::person`). The agent works on the open designs through
//! `solidcraft-agent`, over this window's ordinary control channel (docs/control-protocol.md): a
//! free loopback port and its token, both found in the data folder the launcher gives the app.
//!
//! That folder holds everything this run keeps (settings, recovery, logs), so an installed
//! SolidCraft is left alone.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use clapp_pipe::{Client, SignalDecl, SignalType};
use serde_json::Value;
use solidcraft_ui_egui::SolveApp;
use solidcraft_ui_egui::person::{EDITED, VIEW};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// The app's name in `clatch.json`.
const APP_ID: &str = "com.breksos.solidcraft";
/// The argument `clatch.json` starts the app with.
const APP_MODE: &str = "app";
/// How long the launcher may take to answer before the window opens.
const HANDSHAKE: Duration = Duration::from_secs(10);

/// The link to the launcher, while the app runs.
#[derive(Clone)]
pub struct Link {
    reports: UnboundedSender<(&'static str, Value)>,
    /// The launcher asked the app to end, or is gone.
    quit: Arc<AtomicBool>,
    /// Wakes the window, once there is one.
    window: Arc<OnceLock<egui::Context>>,
    /// The record of this launch's graphics mode, which a normal end updates (`startup`).
    graphics: Arc<OnceLock<PathBuf>>,
}

/// Whether `argv` (without the program's name) says the launcher started the app.
pub fn started_by_launcher(argv: &[OsString]) -> bool {
    argv.first().is_some_and(|first| first == APP_MODE)
}

/// Connects to the launcher when `argv` says the app was started for it (`None` for an ordinary
/// launch), and keeps all of the app's data in the folder the launcher gave. Started that way by
/// anyone else, it has the launcher start the app and ends this process. Call it before anything
/// reads or writes the app's data.
pub fn connect(argv: &[OsString]) -> Result<Option<Link>, String> {
    if !started_by_launcher(argv) {
        return Ok(None);
    }
    if clapp_pipe::clatch_init(APP_ID).map_err(|e| e.to_string())? {
        std::process::exit(0);
    }
    let data_dir = std::env::var_os("CLATCH_DATA_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    let data_dir = data_dir.filter(|dir| dir.is_absolute()).ok_or("Clatch gave no data folder (CLATCH_DATA_DIR)")?;
    std::fs::create_dir_all(&data_dir).map_err(|e| format!("{}: {e}", data_dir.display()))?;
    solidcraft_engine::recovery::use_profile_dir(data_dir);
    let identity = clapp_pipe::Identity::from_env().ok_or("Clatch gave no address to connect to")?;
    let (reports, outgoing) = unbounded_channel();
    let link = Link { reports, quit: Arc::default(), window: Arc::default(), graphics: Arc::default() };
    let (connected, handshake) = sync_channel(1);
    let pipe = link.clone();
    std::thread::Builder::new()
        .name("clatch".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime,
                Err(e) => return drop(connected.send(Err(e.to_string()))),
            };
            runtime.block_on(async {
                match Client::connect(identity, &signals()).await {
                    Ok(client) => {
                        let _ = connected.send(Ok(()));
                        serve(client, outgoing).await;
                        pipe.leaving();
                        pipe.ask_to_quit();
                    }
                    Err(e) => drop(connected.send(Err(e.to_string()))),
                }
            });
        })
        .map_err(|e| e.to_string())?;
    handshake.recv_timeout(HANDSHAKE).map_err(|_| "Clatch didn't answer".to_string())??;
    Ok(Some(link))
}

/// The signals `clatch.json` declares.
fn signals() -> [SignalDecl; 2] {
    let signal = |id: &str, signal_type| SignalDecl { id: id.into(), signal_type };
    [signal(VIEW, SignalType::Buffered), signal(EDITED, SignalType::Context)]
}

/// Answers the launcher and passes the reports on, until the launcher ends the app or is gone.
async fn serve(mut client: Client, mut outgoing: UnboundedReceiver<(&'static str, Value)>) {
    loop {
        tokio::select! {
            ended = client.serve() => {
                if let Err(e) = ended {
                    log::warn!("Clatch: {e}");
                }
                return;
            }
            Some((signal, report)) = outgoing.recv() => {
                if let Err(e) = client.signal(signal, report).await {
                    log::warn!("Clatch: the {signal} signal wasn't sent: {e}");
                }
            }
        }
    }
}

impl Link {
    /// Joins the window to the launcher: its signals, and the launcher's wish to end it.
    pub fn attach(&self, ctx: &egui::Context, app: &mut SolveApp) {
        let _ = self.window.set(ctx.clone());
        app.quit_asked = Some(Arc::clone(&self.quit));
        // Clatch updates what it installed.
        app.updater.managed_elsewhere("Clatch");
        let reports = self.reports.clone();
        app.listen_to_person(Box::new(move |signal, report| {
            // The pipe's end is gone only once the app has been asked to end.
            let _ = reports.send((signal, report));
        }));
    }

    /// Where this launch's graphics record is, for `leaving`.
    pub fn note_graphics_record(&self, record: Option<PathBuf>) {
        if let Some(record) = record {
            let _ = self.graphics.set(record);
        }
    }

    /// The launcher ends the app, and may do so before the window has finished closing: this
    /// end counts as a normal one (no crash report, no safe graphics mode at the next start),
    /// while the window still saves what it can, as it closes.
    fn leaving(&self) {
        solidcraft_engine::crash::end_session();
        if let Some(record) = self.graphics.get()
            && let Err(reason) = crate::startup::update_safe_graphics(record, crate::startup::SafeGraphics::closed_normally)
        {
            log::warn!("Clatch: the graphics record wasn't updated: {reason}");
        }
    }

    /// Asks the window to close as the person would: it asks about unsaved work first.
    fn ask_to_quit(&self) {
        self.quit.store(true, Ordering::Relaxed);
        if let Some(ctx) = self.window.get() {
            ctx.request_repaint();
        }
    }
}
