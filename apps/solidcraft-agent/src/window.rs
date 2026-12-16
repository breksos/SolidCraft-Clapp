//! The open SolidCraft window, over its own control channel on this machine.
//!
//! The app writes its port and a per-launch token into the `control` folder of the data folder Clatch gave it; only the
//! same user can read them.

use std::ffi::OsString;
use std::path::PathBuf;

use serde_json::{Value, json};
use solidcraft_control::auth::App;
use solidcraft_control::client::{CallError, Connection, Request};

const APP: App = App { name: "SolidCraft", data_dir, env, utc, default_port: 27878 };

pub const NOT_RUNNING: &str = "SolidCraft isn't open: start it with `clatch run com.breksos.solidcraft`";

/// The data folder Clatch gives the window, and gives the agent's commands too. A shell without it finds the same folder
/// where Clatch keeps it.
fn data_dir() -> Option<PathBuf> {
    data_dir_from(std::env::var_os("CLATCH_DATA_DIR"), std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")))
}

fn data_dir_from(given: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    match given.filter(|dir| !dir.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir)),
        None => Some(PathBuf::from(home?).join(".clatch").join("appdata").join("com.breksos.solidcraft")),
    }
}

/// SolidCraft's own environment variables, which the window reads too.
fn env(name: &str) -> Option<OsString> {
    std::env::var_os(format!("SOLIDCRAFT_{name}"))
}

fn utc(seconds: u64) -> String {
    format!("{seconds} (seconds since 1970, UTC)")
}

pub struct Window {
    connection: Connection,
}

impl Window {
    pub fn connect() -> Result<Self, String> {
        let port = APP.read_current_port().ok_or(NOT_RUNNING)?;
        Ok(Self { connection: Connection::new(APP, &format!("127.0.0.1:{port}"), None) })
    }

    /// One control method of the window.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.connection.call(Request::new(method, params)).map_err(|error| match error {
            CallError::NotRunning(_) => NOT_RUNNING.into(),
            other => other.message().to_string(),
        })
    }

    /// One command of the design in front, its parameters checked against what the command takes.
    pub fn execute(&mut self, command: &str, params: Value) -> Result<Value, String> {
        self.call("engine.execute", json!({ "command": command, "params": params, "param_check": "strict" }))
    }

    /// Shows the person what was just changed: the start page a fresh window opens on covers the design.
    pub fn reveal(&mut self) {
        // What was asked is done whether or not the design can be brought up.
        if let Ok(list) = self.execute("document.list", json!({}))
            && list["start_page"] == json!(true)
        {
            let _ = self.execute("document.activate", json!({ "document_id": list["active_document_id"] }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_clatch_gives_wins_and_without_it_clatchs_own_place_is_used() {
        assert_eq!(data_dir_from(Some("D:/data".into()), Some("C:/me".into())), Some(PathBuf::from("D:/data")));
        let found = data_dir_from(None, Some("C:/me".into())).unwrap();
        assert!(found.ends_with(".clatch/appdata/com.breksos.solidcraft"), "{found:?}");
        assert_eq!(data_dir_from(Some("".into()), None), None);
    }
}
