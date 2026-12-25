//! Add and Remove per client (ARCHITECTURE.md, "Vox Nubis for AI agents", "Adding Vox Nubis to an agent"): the AI
//! agents found on this computer, whether each has Vox Nubis in its configuration, and adding or removing it there.
//! Both apps show this on the AI Agents page; everything about the files is here, so both treat them alike.
//!
//! - **Only our own entry,** `vox-nubis`, is ever touched, and within it only its command where it is there already:
//!   the rest of the file keeps its form byte for byte, its comments, order, indentation and trailing commas
//!   (`jsonc-parser`'s concrete tree for JSON, `toml_edit` for TOML).
//! - **A backup first:** the file as it was goes beside it as `<file>.vox-nubis-backup` (or to a folder the app names,
//!   the Flatpak's own), then the new text is written beside it as `<file>.vox-nubis-new` and renamed over it, with the
//!   file's own permissions.
//! - **Added with an old path:** an entry whose program is not this one (the app moved, or a Homebrew update changed
//!   its folder) is shown as such, and Add puts the current one in its place.
//! - **The real home** is given by the app: on the Mac the sandbox's `HOME` is the app's container, and the
//!   temporary-exception entitlements name each file relative to the real one ([`entitlement_paths`]).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use jsonc_parser::cst::{CstInputValue, CstObject, CstRootNode};
use jsonc_parser::ParseOptions;
use serde_json::{json, Value};

/// Our entry's name in every client's configuration.
pub const ENTRY: &str = "vox-nubis";
/// The file as it was before Vox Nubis's last change, beside it.
pub const BACKUP_SUFFIX: &str = ".vox-nubis-backup";
/// The new text, written beside the file and renamed over it.
pub const NEW_SUFFIX: &str = ".vox-nubis-new";

/// An AI agent whose configuration Vox Nubis can add itself to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClientId {
    ClaudeCode,
    ClaudeDesktop,
    Codex,
    Opencode,
    Gemini,
    Cursor,
    VsCode,
}

/// Every client, in the order the page lists them.
pub const CLIENTS: [ClientId; 7] = [ClientId::ClaudeCode, ClientId::ClaudeDesktop, ClientId::Codex, ClientId::Opencode, ClientId::Gemini, ClientId::Cursor, ClientId::VsCode];

/// Where the files are: the same clients keep them in different places on Linux and the Mac.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Mac,
}

/// How a client's file is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    /// JSON: the object of servers under `container` at the top; `comments` where the client reads comments and
    /// trailing commas (JSON with comments), else strict JSON, as `JSON.parse` reads it.
    Json { container: &'static str, comments: bool, entry: JsonEntry },
    /// Codex's TOML: `[mcp_servers.vox-nubis]`.
    Toml,
}

/// The shape of a JSON client's entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JsonEntry {
    /// `{"command": ..., "args": [...]}`, as Claude Desktop, Gemini CLI and Cursor take it.
    Plain,
    /// Claude Code's, as `claude mcp add` writes it: `"type": "stdio"` and an empty `env` besides.
    ClaudeCode,
    /// VS Code's: `"type": "stdio"` besides.
    Typed,
    /// opencode's: `"type": "local"`, the command and its arguments as one array, `"enabled": true`.
    Opencode,
}

impl ClientId {
    /// Its key, for the apps and the bridge.
    pub fn key(self) -> &'static str {
        match self {
            ClientId::ClaudeCode => "claude-code",
            ClientId::ClaudeDesktop => "claude-desktop",
            ClientId::Codex => "codex",
            ClientId::Opencode => "opencode",
            ClientId::Gemini => "gemini",
            ClientId::Cursor => "cursor",
            ClientId::VsCode => "vscode",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        CLIENTS.into_iter().find(|client| client.key() == key)
    }

    /// Its name, as its makers write it: a name, not translated.
    pub fn name(self) -> &'static str {
        match self {
            ClientId::ClaudeCode => "Claude Code",
            ClientId::ClaudeDesktop => "Claude Desktop",
            ClientId::Codex => "Codex",
            ClientId::Opencode => "opencode",
            ClientId::Gemini => "Gemini CLI",
            ClientId::Cursor => "Cursor",
            ClientId::VsCode => "VS Code",
        }
    }

    fn format(self) -> Format {
        match self {
            ClientId::ClaudeCode => Format::Json { container: "mcpServers", comments: false, entry: JsonEntry::ClaudeCode },
            ClientId::ClaudeDesktop => Format::Json { container: "mcpServers", comments: false, entry: JsonEntry::Plain },
            ClientId::Codex => Format::Toml,
            ClientId::Opencode => Format::Json { container: "mcp", comments: true, entry: JsonEntry::Opencode },
            ClientId::Gemini => Format::Json { container: "mcpServers", comments: true, entry: JsonEntry::Plain },
            ClientId::Cursor => Format::Json { container: "mcpServers", comments: false, entry: JsonEntry::Plain },
            ClientId::VsCode => Format::Json { container: "servers", comments: true, entry: JsonEntry::Typed },
        }
    }

    /// Its user configuration files, relative to the home folder: the first that exists is the one changed, else the
    /// first is made.
    pub fn files(self, platform: Platform) -> &'static [&'static str] {
        match (self, platform) {
            (ClientId::ClaudeCode, _) => &[".claude.json"],
            (ClientId::ClaudeDesktop, Platform::Mac) => &["Library/Application Support/Claude/claude_desktop_config.json"],
            (ClientId::ClaudeDesktop, Platform::Linux) => &[".config/Claude/claude_desktop_config.json"],
            (ClientId::Codex, _) => &[".codex/config.toml"],
            (ClientId::Opencode, _) => &[".config/opencode/opencode.json", ".config/opencode/opencode.jsonc"],
            (ClientId::Gemini, _) => &[".gemini/settings.json"],
            (ClientId::Cursor, _) => &[".cursor/mcp.json"],
            (ClientId::VsCode, Platform::Mac) => &["Library/Application Support/Code/User/mcp.json"],
            (ClientId::VsCode, Platform::Linux) => &[".config/Code/User/mcp.json"],
        }
    }

    /// The folder whose presence says the client is on this computer, relative to the home folder.
    fn folder(self, platform: Platform) -> &'static str {
        match self {
            ClientId::ClaudeCode => ".claude",
            _ => Path::new(self.files(platform)[0]).parent().and_then(Path::to_str).unwrap_or_default(),
        }
    }
}

/// The program an agent starts: its command and arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub command: String,
    pub args: Vec<String>,
}

impl Program {
    pub fn new(command: impl Into<String>, args: &[&str]) -> Self {
        Program { command: command.into(), args: args.iter().map(|arg| (*arg).to_owned()).collect() }
    }

    /// The command line, quoted for a POSIX shell.
    pub fn line(&self) -> String {
        std::iter::once(&self.command).chain(&self.args).map(|word| quote(word)).collect::<Vec<_>>().join(" ")
    }
}

/// Whether a client has Vox Nubis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    NotAdded,
    Added,
    /// Our entry is there with another program: `command` is its command line.
    OldPath { command: String },
}

/// Why a file could not be read or changed, in English technical words (put inside a translated sentence).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("cannot read {path}: {reason}")]
    Read { path: String, reason: String },
    #[error("{path} is not valid {format}: {reason}")]
    Parse { path: String, format: &'static str, reason: String },
    #[error("{key} in {path} is not an object of servers")]
    NotServers { path: String, key: &'static str },
    #[error("cannot write {path}: {reason}")]
    Write { path: String, reason: String },
    #[error("Vox Nubis runs from a temporary copy ({path}): move it to Applications first")]
    Temporary { path: String },
}

/// A client found on this computer: where its file is, and whether it has Vox Nubis (or why that cannot be read).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub client: ClientId,
    pub path: PathBuf,
    pub state: Result<State, Error>,
}

/// The file Vox Nubis changes for `client`: the first of its files that exists, else the first.
pub fn config_path(client: ClientId, home: &Path, platform: Platform) -> PathBuf {
    let files = client.files(platform);
    files.iter().map(|file| home.join(file)).find(|path| path.exists()).unwrap_or_else(|| home.join(files[0]))
}

/// The clients on this computer (their file or their folder is there), each with its state for `ours`.
pub fn found(home: &Path, platform: Platform, ours: &Program) -> Vec<Found> {
    CLIENTS
        .into_iter()
        .filter_map(|client| {
            let path = config_path(client, home, platform);
            (path.exists() || home.join(client.folder(platform)).is_dir()).then(|| Found { client, state: state(client, &path, ours), path })
        })
        .collect()
}

/// Whether `client`'s file at `path` has Vox Nubis as `ours`; a file that is not there has not.
pub fn state(client: ClientId, path: &Path, ours: &Program) -> Result<State, Error> {
    match read(path)? {
        None => Ok(State::NotAdded),
        Some(text) => state_of_text(client, &text, ours).map_err(|reason| reason.at(path)),
    }
}

/// Adds `ours` to `client`'s file at `path` (or puts it in place of an old one), after a backup: beside the file, or in
/// `backups` where given.
pub fn add(client: ClientId, path: &Path, ours: &Program, backups: Option<&Path>) -> Result<(), Error> {
    let original = read(path)?;
    let text = added_text(client, original.as_deref().unwrap_or_default(), ours).map_err(|reason| reason.at(path))?;
    write(path, &text, original.as_deref(), backups)
}

/// Takes Vox Nubis out of `client`'s file at `path`, after a backup; nothing to do where it is not there.
pub fn remove(client: ClientId, path: &Path, backups: Option<&Path>) -> Result<(), Error> {
    let Some(original) = read(path)? else { return Ok(()) };
    match removed_text(client, &original).map_err(|reason| reason.at(path))? {
        Some(text) => write(path, &text, Some(&original), backups),
        None => Ok(()),
    }
}

/// What a file's text says of Vox Nubis.
pub fn state_of_text(client: ClientId, text: &str, ours: &Program) -> Result<State, Error> {
    let entry = match client.format() {
        Format::Json { container, comments, entry } => {
            let root: Option<Value> = if text.trim().is_empty() { None } else { jsonc_parser::parse_to_serde_value(text, &options(comments)).map_err(|error| parse_error("JSON", error))? };
            let Some(servers) = root.as_ref().and_then(|root| root.get(container)) else { return Ok(State::NotAdded) };
            if !servers.is_object() {
                return Err(Error::NotServers { path: String::new(), key: container });
            }
            servers.get(ENTRY).map(|found| json_program(found, entry))
        }
        Format::Toml => {
            let document: toml_edit::DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| parse_error("TOML", error))?;
            let Some(servers) = document.get("mcp_servers") else { return Ok(State::NotAdded) };
            let servers = servers.as_table_like().ok_or(Error::NotServers { path: String::new(), key: "mcp_servers" })?;
            servers.get(ENTRY).map(|found| {
                let command = found.get("command").and_then(|command| command.as_str()).unwrap_or_default().to_owned();
                let args = found.get("args").and_then(|args| args.as_array()).map(|args| args.iter().filter_map(|arg| arg.as_str().map(str::to_owned)).collect()).unwrap_or_default();
                Program { command, args }
            })
        }
    };
    Ok(match entry {
        None => State::NotAdded,
        Some(found) if found.args == ours.args && same_program(&found.command, &ours.command) => State::Added,
        Some(found) => State::OldPath { command: found.line() },
    })
}

/// The text with `ours` added, or put in place of an old entry's command (the entry's other keys kept).
pub fn added_text(client: ClientId, text: &str, ours: &Program) -> Result<String, Error> {
    match client.format() {
        Format::Json { container, comments, entry } => {
            let root = parse_json(text, comments)?;
            let object = match root.value() {
                None => root.object_value_or_set(),
                Some(value) => value.as_object().ok_or(Error::NotServers { path: String::new(), key: "the file" })?,
            };
            let servers = match object.get(container) {
                Some(property) => property.object_value().ok_or(Error::NotServers { path: String::new(), key: container })?,
                None => object.object_value_or_set(container),
            };
            set_json_entry(&servers, entry, ours);
            let mut written = root.to_string();
            if !written.ends_with('\n') {
                written.push('\n');
            }
            Ok(written)
        }
        Format::Toml => {
            let mut document: toml_edit::DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| parse_error("TOML", error))?;
            let servers = document.entry("mcp_servers").or_insert_with(|| {
                let mut table = toml_edit::Table::new();
                table.set_implicit(true);
                toml_edit::Item::Table(table)
            });
            let servers = servers.as_table_like_mut().ok_or(Error::NotServers { path: String::new(), key: "mcp_servers" })?;
            let args = toml_edit::Array::from_iter(ours.args.iter().map(String::as_str));
            match servers.get_mut(ENTRY).and_then(toml_edit::Item::as_table_like_mut) {
                Some(existing) => {
                    set_toml(existing, "command", toml_edit::Value::from(ours.command.as_str()));
                    set_toml(existing, "args", toml_edit::Value::Array(args));
                }
                None => {
                    let mut table = toml_edit::Table::new();
                    table.insert("command", toml_edit::value(ours.command.as_str()));
                    table.insert("args", toml_edit::Item::Value(toml_edit::Value::Array(args)));
                    servers.insert(ENTRY, toml_edit::Item::Table(table));
                }
            }
            Ok(document.to_string())
        }
    }
}

/// The text without our entry; none where it has none.
pub fn removed_text(client: ClientId, text: &str) -> Result<Option<String>, Error> {
    match client.format() {
        Format::Json { container, comments, .. } => {
            let root = parse_json(text, comments)?;
            let Some(entry) = root.object_value().and_then(|object| object.object_value(container)).and_then(|servers| servers.get(ENTRY)) else { return Ok(None) };
            entry.remove();
            Ok(Some(root.to_string()))
        }
        Format::Toml => {
            let mut document: toml_edit::DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| parse_error("TOML", error))?;
            let removed = document.get_mut("mcp_servers").and_then(toml_edit::Item::as_table_like_mut).and_then(|servers| servers.remove(ENTRY));
            Ok(removed.map(|_| document.to_string()))
        }
    }
}

/// The whole file a person would write to add Vox Nubis to `client` by hand, where its file holds nothing else.
pub fn snippet(client: ClientId, ours: &Program) -> String {
    added_text(client, "", ours).unwrap_or_default()
}

/// The client's own command that adds `ours` for the person (user scope), where it has one.
pub fn add_command(client: ClientId, ours: &Program) -> Option<String> {
    let line = ours.line();
    match client {
        ClientId::ClaudeCode => Some(format!("claude mcp add -s user {ENTRY} -- {line}")),
        ClientId::Codex => Some(format!("codex mcp add {ENTRY} -- {line}")),
        // Gemini's arguments after `--`, so one that starts with a dash is the server's.
        ClientId::Gemini => Some(format!("gemini mcp add -s user {ENTRY} {} -- {}", quote(&ours.command), ours.args.iter().map(|arg| quote(arg)).collect::<Vec<_>>().join(" "))),
        ClientId::VsCode => Some(format!("code --add-mcp {}", quote(&json!({ "name": ENTRY, "command": ours.command, "args": ours.args }).to_string()))),
        ClientId::ClaudeDesktop | ClientId::Opencode | ClientId::Cursor => None,
    }
}

/// The client's own command that removes Vox Nubis (user scope), where it has one.
pub fn remove_command(client: ClientId) -> Option<String> {
    match client {
        ClientId::ClaudeCode => Some(format!("claude mcp remove -s user {ENTRY}")),
        ClientId::Codex => Some(format!("codex mcp remove {ENTRY}")),
        ClientId::Gemini => Some(format!("gemini mcp remove -s user {ENTRY}")),
        _ => None,
    }
}

/// The Mac's temporary-exception entitlement (`com.apple.security.temporary-exception.files.home-relative-path.read-write`):
/// each client's file, its backup and its new text, relative to the home folder, as the sandbox takes them.
pub fn entitlement_paths() -> Vec<String> {
    CLIENTS
        .into_iter()
        .flat_map(|client| client.files(Platform::Mac).iter())
        .flat_map(|file| [format!("/{file}"), format!("/{file}{BACKUP_SUFFIX}"), format!("/{file}{NEW_SUFFIX}")])
        .collect()
}

/// The path to give agents for the program at `executable`: a Homebrew cask's own folder has its version in it
/// (`<prefix>/Caskroom/vox-nubis/2.0.0,2026.../vox-nubis/libexec/vox-nubis`), so its link `<prefix>/bin/vox-nubis` is
/// given, where `exists`, as it outlives updates.
pub fn stable_program(executable: &Path, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let written = executable.to_string_lossy();
    if let Some((prefix, _)) = written.split_once("/Caskroom/") {
        let link = Path::new(prefix).join("bin/vox-nubis");
        if exists(&link) {
            return link;
        }
    }
    executable.to_path_buf()
}

/// Whether `executable` is a temporary copy macOS runs a quarantined app from (App Translocation), which goes away:
/// an agent given its path would find nothing next time.
pub fn is_temporary(executable: &str) -> bool {
    executable.contains("/AppTranslocation/")
}

/// The error for Add where the program is a temporary copy, else none.
pub fn refuse_temporary(ours: &Program) -> Result<(), Error> {
    if is_temporary(&ours.command) {
        return Err(Error::Temporary { path: ours.command.clone() });
    }
    Ok(())
}

impl Error {
    /// The error, naming the file it is about.
    fn at(self, path: &Path) -> Self {
        let named = path.display().to_string();
        match self {
            Error::Parse { format, reason, .. } => Error::Parse { path: named, format, reason },
            Error::NotServers { key, .. } => Error::NotServers { path: named, key },
            other => other,
        }
    }
}

fn parse_error(format: &'static str, error: impl std::fmt::Display) -> Error {
    Error::Parse { path: String::new(), format, reason: error.to_string() }
}

/// JSON with comments and trailing commas where the client reads them, else strict JSON.
fn options(comments: bool) -> ParseOptions {
    ParseOptions {
        allow_comments: comments,
        allow_loose_object_property_names: false,
        allow_trailing_commas: comments,
        allow_missing_commas: false,
        allow_single_quoted_strings: false,
        allow_hexadecimal_numbers: false,
        allow_unary_plus_numbers: false,
        allow_bare_decimal_point_numbers: false,
        allow_non_finite_numbers: false,
        allow_extended_string_escapes: false,
    }
}

/// The file's concrete tree, once its text is what the client reads: the tree itself takes comments always.
fn parse_json(text: &str, comments: bool) -> Result<CstRootNode, Error> {
    if !text.trim().is_empty() {
        jsonc_parser::parse_to_serde_value::<Value>(text, &options(comments)).map_err(|error| parse_error("JSON", error))?;
    }
    CstRootNode::parse(text, &options(comments)).map_err(|error| parse_error("JSON", error))
}

/// A JSON entry's program: its `command` and `args`, or opencode's one array.
fn json_program(entry: &Value, shape: JsonEntry) -> Program {
    let strings = |value: Option<&Value>| -> Vec<String> { value.and_then(Value::as_array).map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect()).unwrap_or_default() };
    match shape {
        JsonEntry::Opencode => {
            let mut words = strings(entry.get("command"));
            let command = if words.is_empty() { String::new() } else { words.remove(0) };
            Program { command, args: words }
        }
        _ => Program { command: entry.get("command").and_then(Value::as_str).unwrap_or_default().to_owned(), args: strings(entry.get("args")) },
    }
}

/// Our entry in `servers`: a new one whole, or an old one's command put right, its other keys left.
fn set_json_entry(servers: &CstObject, shape: JsonEntry, ours: &Program) {
    let strings = |words: &[String]| CstInputValue::Array(words.iter().map(|word| CstInputValue::String(word.clone())).collect());
    let mut whole: Vec<String> = vec![ours.command.clone()];
    whole.extend(ours.args.iter().cloned());
    let command: Vec<(String, CstInputValue)> = match shape {
        JsonEntry::Opencode => vec![("command".into(), strings(&whole))],
        _ => vec![("command".into(), CstInputValue::String(ours.command.clone())), ("args".into(), strings(&ours.args))],
    };
    if let Some(existing) = servers.get(ENTRY).and_then(|property| property.object_value()) {
        for (key, value) in command {
            match existing.get(&key) {
                Some(property) => property.set_value(value),
                None => {
                    existing.append(&key, value);
                }
            }
        }
        return;
    }
    let mut entry: Vec<(String, CstInputValue)> = Vec::new();
    match shape {
        JsonEntry::ClaudeCode | JsonEntry::Typed => entry.push(("type".into(), CstInputValue::String("stdio".into()))),
        JsonEntry::Opencode => entry.push(("type".into(), CstInputValue::String("local".into()))),
        JsonEntry::Plain => {}
    }
    entry.extend(command);
    match shape {
        JsonEntry::ClaudeCode => entry.push(("env".into(), CstInputValue::Object(Vec::new()))),
        JsonEntry::Opencode => entry.push(("enabled".into(), CstInputValue::Bool(true))),
        _ => {}
    }
    match servers.get(ENTRY) {
        Some(property) => property.set_value(CstInputValue::Object(entry)),
        None => {
            servers.append(ENTRY, CstInputValue::Object(entry));
        }
    }
}

/// A key of an existing TOML entry set to `value`, keeping the decoration (spacing, a comment after it) it had.
fn set_toml(table: &mut dyn toml_edit::TableLike, key: &str, mut value: toml_edit::Value) {
    match table.get_mut(key) {
        Some(item) => {
            if let Some(old) = item.as_value() {
                *value.decor_mut() = old.decor().clone();
            }
            *item = toml_edit::Item::Value(value);
        }
        None => {
            table.insert(key, toml_edit::Item::Value(value));
        }
    }
}

/// Whether two commands start the same program: the same words, or the same file once links and `PATH` are followed.
fn same_program(one: &str, other: &str) -> bool {
    one == other || matches!((resolve(one), resolve(other)), (Some(one), Some(other)) if one == other)
}

/// The file a command names: a path as it is, a bare name looked up on `PATH`; links followed.
fn resolve(command: &str) -> Option<PathBuf> {
    if command.is_empty() {
        return None;
    }
    if command.contains('/') {
        return fs::canonicalize(command).ok();
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|folder| folder.join(command)).find(|candidate| candidate.is_file()).and_then(|found| fs::canonicalize(found).ok())
}

/// A word quoted for a POSIX shell where it needs it.
fn quote(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|letter| letter.is_ascii_alphanumeric() || "-_./=:@+,".contains(letter)) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// The file's text; none where it is not there.
fn read(path: &Path) -> Result<Option<String>, Error> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::Read { path: path.display().to_string(), reason: error.to_string() }),
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut named = path.as_os_str().to_owned();
    named.push(suffix);
    PathBuf::from(named)
}

/// Writes `text` to the file at `path` (through a link, to the file it names): the old text (`original`) first to its
/// backup, then the new beside it and renamed over it, both with the file's permissions. Where nothing may be made
/// beside it (a file the Flatpak's file chooser gave), the file itself is written, its backup being safe.
fn write(path: &Path, text: &str, original: Option<&str>, backups: Option<&Path>) -> Result<(), Error> {
    let target = if path.is_symlink() { fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()) } else { path.to_path_buf() };
    let failed = |at: &Path, error: std::io::Error| Error::Write { path: at.display().to_string(), reason: error.to_string() };
    let mode = permissions(&target);
    if let Some(original) = original {
        let backup = match backups {
            Some(folder) => {
                fs::create_dir_all(folder).map_err(|error| failed(folder, error))?;
                folder.join(format!("{}{BACKUP_SUFFIX}", target.file_name().and_then(|name| name.to_str()).unwrap_or("config")))
            }
            None => with_suffix(&target, BACKUP_SUFFIX),
        };
        create(&backup, original.as_bytes(), mode).map_err(|error| failed(&backup, error))?;
    }
    let new = with_suffix(&target, NEW_SUFFIX);
    let renamed = create(&new, text.as_bytes(), mode).and_then(|()| fs::rename(&new, &target));
    if renamed.is_err() {
        let _ = fs::remove_file(&new);
        create(&target, text.as_bytes(), mode).map_err(|error| failed(&target, error))?;
    }
    Ok(())
}

/// The file's permissions (0600 where it is not there yet: these files can hold keys), for its backup and new text.
fn permissions(path: &Path) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).map(|metadata| metadata.permissions().mode() & 0o777).unwrap_or(0o600)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        0o600
    }
}

/// Writes `bytes` to `path`, made or replaced, with `mode`.
fn create(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(mode);
        let mut file = options.open(path)?;
        file.set_permissions(fs::Permissions::from_mode(mode))?;
        file.write_all(bytes)?;
        file.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
        let mut file = options.open(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_homebrew_casks_versioned_folder_gives_its_link() {
        let cask = Path::new("/home/linuxbrew/.linuxbrew/Caskroom/vox-nubis/2.0.0,202612251530/vox-nubis/libexec/vox-nubis");
        assert_eq!(stable_program(cask, |_| true), Path::new("/home/linuxbrew/.linuxbrew/bin/vox-nubis"));
        assert_eq!(stable_program(cask, |_| false), cask);
        let tarball = Path::new("/home/ann/.local/opt/vox-nubis/libexec/vox-nubis");
        assert_eq!(stable_program(tarball, |_| true), tarball);
        assert!(is_temporary("/private/var/folders/x/AppTranslocation/1234/d/Vox Nubis.app/Contents/MacOS/Vox Nubis"));
        assert!(refuse_temporary(&Program::new("/Applications/Vox Nubis.app/Contents/MacOS/Vox Nubis", &["--mcp"])).is_ok());
    }

    #[test]
    fn commands_are_quoted_for_a_shell() {
        let mac = Program::new("/Applications/Vox Nubis.app/Contents/MacOS/Vox Nubis", &["--mcp"]);
        assert_eq!(mac.line(), "'/Applications/Vox Nubis.app/Contents/MacOS/Vox Nubis' --mcp");
        let flatpak = Program::new("flatpak", &["run", "dev.hviid.VoxNubis", "--mcp"]);
        assert_eq!(add_command(ClientId::ClaudeCode, &flatpak).unwrap(), "claude mcp add -s user vox-nubis -- flatpak run dev.hviid.VoxNubis --mcp");
        assert_eq!(add_command(ClientId::Gemini, &flatpak).unwrap(), "gemini mcp add -s user vox-nubis flatpak -- run dev.hviid.VoxNubis --mcp");
        assert_eq!(add_command(ClientId::VsCode, &flatpak).unwrap(), r#"code --add-mcp '{"args":["run","dev.hviid.VoxNubis","--mcp"],"command":"flatpak","name":"vox-nubis"}'"#);
        assert_eq!(add_command(ClientId::Cursor, &flatpak), None);
        assert_eq!(quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn the_entitlements_name_each_file_its_backup_and_its_new_text() {
        let paths = entitlement_paths();
        assert_eq!(paths.len(), 24);
        assert!(paths.contains(&"/.claude.json".to_owned()) && paths.contains(&"/.claude.json.vox-nubis-backup".to_owned()));
        assert!(paths.contains(&"/Library/Application Support/Claude/claude_desktop_config.json.vox-nubis-new".to_owned()));
        assert!(paths.iter().all(|path| path.starts_with('/') && !path.ends_with('/')), "files, never folders");
    }
}
