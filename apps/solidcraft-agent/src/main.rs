//! `solidcraft` in an agent's shell: the design the person has open in the SolidCraft window, for the agent beside them.
//!
//! Every command acts on the open window; there is no design without one. Changes show there at once and go into the
//! undo history they share. The commands are the ones `clatch.json` declares, so a launcher can allow each on its own.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod args;
mod window;

use std::io::Write as _;
use std::path::{Path, PathBuf};

use args::Args;
use serde_json::{Map, Value, json};
use window::Window;

const HELP: &str = "\
solidcraft: work on the design open in the SolidCraft window, beside the person

Changes appear in the window at once and share its undo history. Nothing reaches the file until `save`.
Lengths are millimetres and angles degrees unless an expression names a unit (\"2 in\", \"width / 2\").

usage: solidcraft <command> [arguments]

  status                          the open designs, the one in front and what the person has selected
  inspect [--full] [--measure]    parameters, timeline, bodies and sketches of the design in front
  inspect <feature>               one feature's definition, as `edit` changes it
  measure [body]...               volume, area, mass and bounding box, of all bodies or the named ones
  measure <item> [item]           the size of one face or edge, or the distance between two
  look [--window] [--width N] [--height N] [--out file.png]
                                  a picture of the model, or of the whole window; prints the PNG's path
  view <name>                     front, back, top, bottom, left, right, iso, home or fit
  select [item]... [--add]        select items for the person to see; with no item, clear the selection
  set <name> <expression> [--new] [--unit mm]
                                  change a parameter, or add one with --new
  edit <feature> <field=value>... change a feature; the fields are those of `inspect <feature>`
  undo                            take back the last change, yours or the person's
  redo                            make the undone change again
  open <file>                     open a design, or a STEP, STL, DXF... file, in a tab of its own
  new [name]                      a new empty design in a tab of its own
  tab <document_id>               bring another open design to the front
  save [file.sc]                  save to the design's own file, or to a new one
  export <file> [--format f]      write STEP, STL, 3MF, OBJ, glTF... by the file's extension
  commands [word]                 every other command, or the ones about a word
  do <command> [key=value]...     run one of them; `do <command> --help` describes it

An item is body:NAME, feature:ID, face:BODY#INDEX, edge:BODY@x,y,z, or a JSON selection item.
";

fn main() {
    let code = match run(std::env::args().skip(1)) {
        Ok(text) => {
            // A reader that stopped early (`| head`) is no failure.
            let _ = writeln!(std::io::stdout().lock(), "{}", text.trim_end());
            0
        }
        Err(why) => {
            let _ = writeln!(std::io::stderr().lock(), "solidcraft: {why}");
            1
        }
    };
    std::process::exit(code);
}

fn run(mut argv: impl Iterator<Item = String>) -> Result<String, String> {
    let command = argv.next().unwrap_or_default();
    if matches!(command.as_str(), "" | "-h" | "--help" | "help") {
        return Ok(HELP.into());
    }
    let mut args = Args::parse(argv)?;
    if args.help && command != "do" {
        return Ok(HELP.into());
    }
    match command.as_str() {
        "status" => {
            args.finish()?;
            status(&mut Window::connect()?)
        }
        "inspect" => {
            let feature = args.next_if_any();
            let (full, measure) = (args.flag("full"), args.flag("measure"));
            args.finish()?;
            let mut window = Window::connect()?;
            let result = match feature {
                Some(feature) => window.execute("timeline.inspect", json!({ "feature": id_or_name(&feature) }))?,
                None => {
                    let mut params = json!({ "timeline": if full { json!(true) } else { json!("summary") } });
                    if measure {
                        params["measure"] = json!(true);
                    }
                    window.call("document.inspect", params)?
                }
            };
            Ok(pretty(&result))
        }
        "measure" => {
            let params = measure_params(args.rest())?;
            args.finish()?;
            Window::connect()?.execute("inspect.measure", params).map(|result| pretty(&result))
        }
        "look" => look(args),
        "view" => {
            let view = args.next("a view: front, back, top, bottom, left, right, iso, home or fit")?;
            args.finish()?;
            let mut window = Window::connect()?;
            window.call("ui.view", json!({ "view": view }))?;
            window.reveal();
            Ok(format!("view {view}"))
        }
        "select" => {
            let items = args.rest().iter().map(|item| selection_item(item)).collect::<Result<Vec<_>, _>>()?;
            let mut params = json!({ "items": items });
            if args.flag("add") {
                params["add"] = json!(true);
            }
            args.finish()?;
            change("select.set", params)
        }
        "set" => {
            let name = args.next("a parameter's name")?;
            let expression = args.next("its value, such as 25 or \"width / 2\"")?;
            let mut params = json!({ "name": name, "expression": expression });
            if let Some(unit) = args.option("unit") {
                params["unit"] = json!(unit);
            }
            let command = if args.flag("new") { "parameters.add" } else { "parameters.change" };
            args.finish()?;
            change(command, params)
        }
        "edit" => {
            let feature = args.next("a feature's id or name: see `solidcraft inspect`")?;
            let fields = args.rest();
            args.finish()?;
            if fields.is_empty() {
                return Err("name what to change as field=value: `solidcraft inspect <feature>` shows the fields".into());
            }
            let set = key_values(&fields, &Value::Null)?;
            change("timeline.edit", json!({ "feature": id_or_name(&feature), "set": set }))
        }
        "undo" => {
            args.finish()?;
            change("edit.undo", json!({}))
        }
        "redo" => {
            args.finish()?;
            change("edit.redo", json!({}))
        }
        "open" => {
            let path = absolute(&args.next("a file")?)?;
            args.finish()?;
            change("doc.open", json!({ "path": path, "new_tab": true }))
        }
        "new" => {
            let mut params = json!({ "new_tab": true });
            if let Some(name) = args.next_if_any() {
                params["name"] = json!(name);
            }
            args.finish()?;
            change("file.new", params)
        }
        "tab" => {
            let id = args.next("a document_id of `solidcraft status`")?;
            args.finish()?;
            Window::connect()?.execute("document.activate", json!({ "document_id": id_or_name(&id) })).map(|result| pretty(&result))
        }
        "save" => {
            let path = args.next_if_any().map(|path| absolute(&path)).transpose()?;
            args.finish()?;
            let mut window = Window::connect()?;
            let result = match path {
                Some(path) => window.execute("file.save_as", json!({ "path": path }))?,
                None => window.execute("file.save", json!({}))?,
            };
            Ok(pretty(&result))
        }
        "export" => {
            let path = absolute(&args.next("the file to write")?)?;
            let mut params = json!({ "path": path });
            if let Some(format) = args.option("format") {
                params["format"] = json!(format);
            }
            args.finish()?;
            Window::connect()?.execute("file.export", params).map(|result| pretty(&result))
        }
        "commands" => {
            let word = args.next_if_any().map(|w| w.to_lowercase());
            args.finish()?;
            let list = Window::connect()?.call("engine.commands", json!({}))?;
            command_list(&list, word.as_deref())
        }
        "do" => run_command(args),
        _ => Err(format!("unknown command {command:?}: see `solidcraft --help`")),
    }
}

/// Runs a command that changes what the person sees, and shows it to them.
fn change(command: &str, params: Value) -> Result<String, String> {
    let mut window = Window::connect()?;
    let result = window.execute(command, params)?;
    window.reveal();
    Ok(pretty(&result))
}

fn status(window: &mut Window) -> Result<String, String> {
    let mut list = window.execute("document.list", json!({}))?;
    let selection = window.call("document.selection", json!({}))?;
    let ui = window.call("ui.inspect", json!({}))?;
    if let Some(fields) = list.as_object_mut() {
        fields.insert("selection".into(), selection["selection"].clone());
        // What the person is in the middle of, so as not to change the design under them.
        for key in ["tool", "dialog", "status"] {
            fields.insert(key.into(), ui[key].clone());
        }
    }
    Ok(pretty(&list))
}

fn look(mut args: Args) -> Result<String, String> {
    let window_too = args.flag("window");
    let (width, height) = (args.number("width")?, args.number("height")?);
    let out = args.option("out").map(|out| absolute(&out)).transpose()?;
    args.finish()?;
    let path = match out {
        Some(out) => PathBuf::from(out),
        None => picture_path()?,
    };
    // Never over a file that is there.
    if path.exists() {
        return Err(format!("{} is there already: name another file", path.display()));
    }
    let mut window = Window::connect()?;
    let mut params = json!({ "path": path });
    if window_too {
        if width.is_some() || height.is_some() {
            return Err("--width and --height are for the model's picture: a window's is its own size".into());
        }
        window.reveal();
        window.call("ui.screenshot", params)?;
    } else {
        for (key, value) in [("width", width), ("height", height)] {
            if let Some(value) = value {
                params[key] = json!(value);
            }
        }
        window.call("ui.render", params)?;
    }
    Ok(path.display().to_string())
}

/// A free name in the temporary folder.
fn picture_path() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("solidcraft-pictures");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    Ok(dir.join(format!("design-{now}-{}.png", std::process::id())))
}

/// What `measure` was given: bodies by name, or faces and edges.
fn measure_params(given: Vec<String>) -> Result<Value, String> {
    if given.is_empty() {
        return Ok(json!({}));
    }
    let is_item = |word: &String| word.starts_with('{') || word.starts_with("face:") || word.starts_with("edge:");
    if given.iter().all(is_item) {
        let items = given.iter().map(|item| selection_item(item)).collect::<Result<Vec<_>, _>>()?;
        return Ok(json!({ "items": items }));
    }
    if given.iter().any(is_item) {
        return Err("measure bodies, or faces and edges: not both at once".into());
    }
    let bodies: Vec<&str> = given.iter().map(|body| body.strip_prefix("body:").unwrap_or(body)).collect();
    Ok(json!({ "bodies": bodies }))
}

/// `body:NAME`, `feature:ID`, `face:BODY#INDEX` or `edge:BODY@x,y,z` as a selection item.
fn selection_item(text: &str) -> Result<Value, String> {
    let bad = || format!("{text:?} is not an item: body:NAME, feature:ID, face:BODY#INDEX or edge:BODY@x,y,z");
    if text.starts_with('{') {
        return serde_json::from_str(text).map_err(|_| bad());
    }
    let (kind, rest) = text.split_once(':').ok_or_else(bad)?;
    match kind {
        "body" => Ok(json!({ "type": "body", "name": rest })),
        "feature" => Ok(json!({ "type": "feature", "id": rest.parse::<u64>().map_err(|_| bad())? })),
        "face" | "edge" => {
            // A body's name may itself hold `#` or `@`: the last one is meant.
            if let Some((body, point)) = rest.rsplit_once('@') {
                let point: Vec<f64> = point.split(',').map(|n| n.trim().parse()).collect::<Result<_, _>>().map_err(|_| bad())?;
                if point.len() != 3 {
                    return Err(bad());
                }
                Ok(json!({ "type": kind, "body": body, "point": point }))
            } else {
                let (body, index) = rest.rsplit_once('#').ok_or_else(bad)?;
                Ok(json!({ "type": kind, "body": body, "index": index.parse::<u64>().map_err(|_| bad())? }))
            }
        }
        _ => Err(bad()),
    }
}

/// A number is an id; anything else is a name.
fn id_or_name(text: &str) -> Value {
    text.parse::<u64>().map_or_else(|_| json!(text), |id| json!(id))
}

/// `key=value` words, or JSON objects, as one object, typed by `properties` where those are known.
fn key_values(given: &[String], properties: &Value) -> Result<Map<String, Value>, String> {
    let mut values = Map::new();
    for word in given {
        match word.split_once('=') {
            Some((key, value)) if !word.starts_with('{') => {
                values.insert(key.into(), args::typed(&properties[key], value));
            }
            _ => match serde_json::from_str(word) {
                Ok(Value::Object(object)) => values.extend(object),
                _ => return Err(format!("{word:?} is neither key=value nor a JSON object")),
            },
        }
    }
    Ok(values)
}

fn command_list(list: &Value, word: Option<&str>) -> Result<String, String> {
    let mut text = String::new();
    for command in list.as_array().into_iter().flatten() {
        let field = |key: &str| command[key].as_str().unwrap_or_default();
        let (id, label) = (field("id"), field("label"));
        match word {
            None => text.push_str(&format!("{id}  {label}\n")),
            Some(word) if id.contains(word) || label.to_lowercase().contains(word) => {
                let params: String = field("params").chars().take(200).collect();
                text.push_str(&format!("{id}  {label}: {params}\n"));
            }
            Some(_) => {}
        }
    }
    if text.is_empty() {
        return Err("no command is about that: `solidcraft commands` lists them all".into());
    }
    text.push_str("\n`solidcraft do <command> --help` says what a command takes.");
    Ok(text)
}

fn run_command(mut args: Args) -> Result<String, String> {
    let command = args.next("a command: see `solidcraft commands`")?;
    let given = args.rest();
    // Words that are also options here, such as `format`, are given as key=value.
    args.finish()?;
    let mut window = Window::connect()?;
    let about = window.execute("engine.describe", json!({ "command": command }))?;
    if args.help {
        let input = if about["input"].is_null() { String::new() } else { format!("\n\nschema: {}", pretty(&about["input"])) };
        return Ok(format!("{command}\n\n{}{input}", about["params"].as_str().unwrap_or_default()));
    }
    let mut values = key_values(&given, &about["input"]["properties"])?;
    absolute_paths(&command, &mut values)?;
    let result = window.execute(&command, Value::Object(values))?;
    window.reveal();
    Ok(pretty(&result))
}

/// The window has a working folder of its own, so a path it gets has to be whole. Only the commands that work with
/// files take a `path` that is one; elsewhere the word means a sweep's or a part's.
fn absolute_paths(command: &str, values: &mut Map<String, Value>) -> Result<(), String> {
    const FILE_COMMANDS: &[&str] = &["file.", "doc.", "pointcloud.", "drawing.", "component.insert", "canvas.", "plugin."];
    if !FILE_COMMANDS.iter().any(|prefix| command.starts_with(prefix)) {
        return Ok(());
    }
    for (key, value) in values {
        if matches!(key.as_str(), "path" | "file" | "folder" | "split_folder")
            && let Value::String(path) = value
        {
            *path = absolute(path)?;
        }
    }
    Ok(())
}

fn absolute(path: &str) -> Result<String, String> {
    std::path::absolute(Path::new(path)).map(|p| p.to_string_lossy().into_owned()).map_err(|e| format!("{path:?}: {e}"))
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn items_name_bodies_features_faces_and_edges() {
        assert_eq!(selection_item("body:Body 1"), Ok(json!({ "type": "body", "name": "Body 1" })));
        assert_eq!(selection_item("feature:7"), Ok(json!({ "type": "feature", "id": 7 })));
        assert_eq!(selection_item("face:Body#1#3"), Ok(json!({ "type": "face", "body": "Body#1", "index": 3 })));
        assert_eq!(selection_item("edge:Body1@0, -5.5,10"), Ok(json!({ "type": "edge", "body": "Body1", "point": [0.0, -5.5, 10.0] })));
        for bad in ["Body1", "feature:Box", "face:Body1", "edge:Body1@1,2", "{nonsense"] {
            assert!(selection_item(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn measure_takes_bodies_or_faces_and_edges_but_not_both() {
        assert_eq!(measure_params(vec![]), Ok(json!({})));
        assert_eq!(measure_params(words(&["body:A", "B"])), Ok(json!({ "bodies": ["A", "B"] })));
        assert_eq!(measure_params(words(&["face:A#0"])), Ok(json!({ "items": [{ "type": "face", "body": "A", "index": 0 }] })));
        assert!(measure_params(words(&["A", "face:A#0"])).is_err());
    }

    #[test]
    fn a_features_fields_keep_dotted_names_and_expressions() {
        let set = key_values(&words(&["extent.distance=30", "plane.distance=width / 2", r#"{"name2":true}"#]), &Value::Null).unwrap();
        assert_eq!(Value::Object(set), json!({ "extent.distance": 30, "plane.distance": "width / 2", "name2": true }));
        assert!(key_values(&words(&["30"]), &Value::Null).is_err());
    }

    #[test]
    fn only_the_files_of_file_commands_are_made_whole() {
        let mut values = json!({ "path": "a.stl", "name": "a.stl" }).as_object().cloned().unwrap();
        absolute_paths("file.export_step", &mut values).unwrap();
        assert!(Path::new(values["path"].as_str().unwrap()).is_absolute());
        assert_eq!(values["name"], "a.stl");
        let mut sweep = json!({ "path": "Sketch2" }).as_object().cloned().unwrap();
        absolute_paths("solid.sweep", &mut sweep).unwrap();
        assert_eq!(sweep["path"], "Sketch2");
    }
}
