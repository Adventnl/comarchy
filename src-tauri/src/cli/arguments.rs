use serde_json::{Map, Value};
use std::{
    io::{self, Read},
    path::Path,
};

const COMMANDS: &str = include_str!("commands.txt");

pub(crate) fn validate(command: &str, params: &Value) -> Result<(), String> {
    let spec = specification(command)?;
    let params = params
        .as_object()
        .ok_or("Command parameters must be an object.")?;
    for parameter in params.keys() {
        if !spec.iter().any(|(name, kind)| {
            *kind != "local"
                && (key(name.trim_start_matches(['-', '?', '+', '*'])) == *parameter
                    || (*kind == "stdin" && parameter == "text"))
        }) {
            return Err(format!("Unknown parameter {parameter:?} for {command}."));
        }
    }
    Ok(())
}

pub(super) enum Action {
    Print(String),
    Call {
        command: String,
        params: Value,
        raw: bool,
        follow: bool,
    },
}

pub(super) fn parse(mut args: Vec<String>) -> Result<Action, String> {
    if args.first().is_some_and(|first| first == "--version") {
        return Ok(Action::Print(format!(
            "comarchy {}",
            env!("CARGO_PKG_VERSION")
        )));
    }
    let help = args.is_empty()
        || matches!(
            args.first().map(String::as_str),
            Some("help" | "-h" | "--help")
        )
        || args
            .iter()
            .take_while(|arg| *arg != "--")
            .any(|arg| arg == "--help" || arg == "-h");
    if help {
        args.retain(|arg| !matches!(arg.as_str(), "help" | "-h" | "--help"));
        let prefix = args.join(" ");
        let lines: Vec<_> = COMMANDS
            .lines()
            .filter(|line| line.starts_with(&prefix))
            .collect();
        if lines.is_empty() {
            return Err("Unknown command. Run comarchy help.".into());
        }
        return Ok(Action::Print(format!(
            "Usage: comarchy <command> [arguments]\n\n{}\n\nMost commands emit JSON. Use --raw for bytes or call COMMAND --json OBJECT for structured input.",
            lines.join("\n")
        )));
    }
    if args.first().is_some_and(|first| first == "call") {
        let request = match args.as_slice() {
            [_, group, verb, flag, input] if flag == "--json" => {
                Some((format!("{group} {verb}"), input))
            }
            [_, command, flag, input] if command == "clean" && flag == "--json" => {
                Some((command.clone(), input))
            }
            _ => None,
        };
        let (command, input) =
            request.ok_or("Usage: comarchy call COMMAND --json OBJECT (or --json - for stdin)")?;
        let input = if input == "-" {
            read_input()?
        } else {
            input.clone()
        };
        let params: Value =
            serde_json::from_str(&input).map_err(|err| format!("Invalid JSON: {err}"))?;
        validate(&command, &params)?;
        return Ok(Action::Call {
            command,
            params,
            raw: false,
            follow: false,
        });
    }
    let name_words = if args[0] == "clean" { 1 } else { 2 };
    if args.len() < name_words {
        return Err(format!("Choose a command. Run comarchy help {}.", args[0]));
    }
    let command = args[..name_words].join(" ");
    let spec = specification(&command)?;
    let mut params = Map::new();
    let mut positionals = Vec::new();
    let mut raw = false;
    let mut follow = false;
    let mut flags = true;
    let mut input = args.into_iter().skip(name_words);
    while let Some(arg) = input.next() {
        if flags && arg == "--" {
            flags = false;
            continue;
        }
        if flags && arg.starts_with("--") {
            let (flag, assigned) = arg
                .split_once('=')
                .map_or((arg.as_str(), None), |(flag, value)| {
                    (flag, Some(value.to_owned()))
                });
            let (_, kind) = spec
                .iter()
                .find(|(name, _)| *name == flag)
                .ok_or_else(|| format!("Unknown option {flag}. Run comarchy help {command}."))?;
            match *kind {
                "bool" => {
                    if assigned.is_some() {
                        return Err(format!("{flag} takes no value."));
                    }
                    insert(&mut params, &flag[2..], Value::Bool(true), false)?;
                }
                "local" => {
                    if assigned.is_some() {
                        return Err(format!("{flag} takes no value."));
                    }
                    if flag == "--raw" {
                        raw = true;
                    } else {
                        follow = true;
                    }
                }
                "stdin" => {
                    if assigned.is_some() {
                        return Err(format!("{flag} takes no value."));
                    }
                    insert(&mut params, "text", Value::String(read_input()?), false)?;
                }
                kind => {
                    let value = assigned
                        .or_else(|| input.next())
                        .ok_or_else(|| format!("{flag} needs a value."))?;
                    insert(
                        &mut params,
                        &flag[2..],
                        convert(kind, value)?,
                        kind == "paths",
                    )?;
                }
            }
        } else {
            positionals.push(arg);
        }
    }
    let mut values = positionals.into_iter();
    for (argument, kind) in spec.iter().filter(|(name, _)| !name.starts_with("--")) {
        let name = argument.trim_start_matches(['?', '+', '*']);
        if argument.starts_with(['+', '*']) {
            let rest: Vec<_> = values
                .by_ref()
                .map(|value| convert(kind, value))
                .collect::<Result<_, _>>()?;
            if argument.starts_with('+') && rest.is_empty() {
                return Err(format!("Provide at least one {name}."));
            }
            params.insert(key(name), Value::Array(rest));
        } else if let Some(value) = values.next() {
            insert(&mut params, name, convert(kind, value)?, false)?;
        } else if !argument.starts_with('?') {
            return Err(format!("Missing {name}. Run comarchy help {command}."));
        }
    }
    if values.next().is_some() {
        return Err(format!("Extra arguments. Run comarchy help {command}."));
    }
    if spec
        .iter()
        .any(|(name, kind)| (*name == "--cwd" || *name == "?cwd") && *kind == "path")
        && !params.contains_key("cwd")
        && command != "session new"
    {
        params.insert("cwd".into(), convert("path", ".".into())?);
    }
    Ok(Action::Call {
        command,
        params: Value::Object(params),
        raw,
        follow,
    })
}

fn specification(command: &str) -> Result<Vec<(&'static str, &'static str)>, String> {
    let mut lines = COMMANDS
        .lines()
        .filter_map(|line| line.split_once(" | ").map(|parts| parts.0));
    let line = lines
        .find_map(|line| {
            line.strip_prefix(command)
                .filter(|rest| rest.is_empty() || rest.starts_with(' '))
        })
        .ok_or_else(|| format!("Unknown command {command:?}. Run comarchy help."))?;
    Ok(line
        .split_whitespace()
        .map(|field| field.split_once(':').unwrap_or((field, "text")))
        .collect())
}

fn key(name: &str) -> String {
    let mut parts = name.split('-');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let mut chars = part.chars();
        out.extend(chars.next().map(|ch| ch.to_ascii_uppercase()));
        out.extend(chars);
    }
    out
}

fn insert(
    params: &mut Map<String, Value>,
    name: &str,
    value: Value,
    repeated: bool,
) -> Result<(), String> {
    let name = key(name);
    if repeated {
        params
            .entry(name)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .unwrap()
            .push(value);
    } else if params.insert(name.clone(), value).is_some() {
        return Err(format!("{name} was supplied twice."));
    }
    Ok(())
}

fn convert(kind: &str, value: String) -> Result<Value, String> {
    match kind {
        "num" => value
            .parse::<u64>()
            .map(Value::from)
            .map_err(|_| format!("Expected a nonnegative integer, got {value:?}.")),
        "boolval" => value
            .parse::<bool>()
            .map(Value::from)
            .map_err(|_| format!("Expected true or false, got {value:?}.")),
        "json" => serde_json::from_str(&value).map_err(|err| format!("Invalid JSON: {err}")),
        "path" | "paths" => {
            let path = Path::new(&value);
            let path = if path.is_absolute() {
                path.to_owned()
            } else {
                std::env::current_dir()
                    .map_err(|error| error.to_string())?
                    .join(path)
            };
            Ok(Value::String(
                path.into_os_string()
                    .into_string()
                    .map_err(|_| "Path is not valid Unicode.")?,
            ))
        }
        _ => Ok(Value::String(value)),
    }
}

fn read_input() -> Result<String, String> {
    let mut text = String::new();
    io::stdin()
        .take(1024 * 1024)
        .read_to_string(&mut text)
        .map_err(|err| err.to_string())?;
    if text.len() == 1024 * 1024 {
        return Err("Standard input exceeds the 1 MiB request limit.".into());
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(arguments: &[&str]) -> (String, Value) {
        match parse(arguments.iter().map(|value| (*value).into()).collect()).unwrap() {
            Action::Call {
                command, params, ..
            } => (command, params),
            Action::Print(_) => panic!("expected a command"),
        }
    }

    #[test]
    fn batch_urls_and_pagination_flags_keep_their_json_types() {
        let (_, clone) = call(&[
            "repo",
            "clone",
            "https://github.com/user/one",
            "https://github.com/user/two",
            "--parent",
            ".",
            "--open",
        ]);
        assert_eq!(clone["urls"].as_array().unwrap().len(), 2);
        assert!(Path::new(clone["parent"].as_str().unwrap()).is_absolute());
        assert_eq!(clone["open"], true);
        let (_, branches) = call(&["branch", "list", "--offset=12"]);
        assert_eq!(branches["offset"], 12);
    }

    #[test]
    fn destructive_flags_are_explicit_and_unrecognized_api_parameters_fail() {
        let (command, params) = call(&["clean", "--all"]);
        assert_eq!(command, "clean");
        assert_eq!(params["all"], true);
        assert!(params.get("apply").is_none());
        assert!(validate("clean", &serde_json::json!({"delete": true})).is_err());
        assert!(parse(
            ["git", "discard", "file", "--yes=false"]
                .map(str::to_owned)
                .to_vec()
        )
        .is_err());
    }
}
