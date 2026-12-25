//! Add and Remove per client against sample files of each client's own format (`fixtures/mcp-clients/`), written as
//! each client writes them: Claude Code's `~/.claude.json` (2.1), Claude Desktop's `claude_desktop_config.json`,
//! Codex's `config.toml` in its current form (`[mcp_servers.x]` with `[mcp_servers.x.env]`, `enabled`,
//! `startup_timeout_sec`, servers by `url`) and its older one (an inline `env`, `startup_timeout_ms`) and an inline
//! table, opencode's `opencode.json` and `opencode.jsonc` (the `mcp` object, `"type": "local"`, the command as an
//! array), Gemini CLI's `settings.json` in its nested form (0.3 on) and its flat one, Cursor's `mcp.json` and VS
//! Code's `mcp.json` (JSON with comments, `servers` and `inputs`).

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use vox_core::mcp::clients::{self, ClientId, Platform, Program, State};

fn fixture(name: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcp-clients").join(name)).unwrap()
}

fn ours() -> Program {
    Program::new("/home/ann/.local/opt/vox-nubis/libexec/vox-nubis", &["--mcp"])
}

/// Every sample, with its client.
const SAMPLES: &[(ClientId, &str)] = &[
    (ClientId::ClaudeCode, "claude-code.json"),
    (ClientId::ClaudeCode, "claude-code-fresh.json"),
    (ClientId::ClaudeDesktop, "claude-desktop.json"),
    (ClientId::Codex, "codex-current.toml"),
    (ClientId::Codex, "codex-older.toml"),
    (ClientId::Codex, "codex-inline.toml"),
    (ClientId::Opencode, "opencode.json"),
    (ClientId::Opencode, "opencode.jsonc"),
    (ClientId::Gemini, "gemini-settings.json"),
    (ClientId::Gemini, "gemini-settings-flat.json"),
    (ClientId::Cursor, "cursor-mcp.json"),
    (ClientId::VsCode, "vscode-mcp.json"),
];

/// The file's text as a value, comments and trailing commas allowed, for comparing what it says.
fn value(client: ClientId, text: &str) -> Value {
    if client == ClientId::Codex {
        let table: toml_edit::DocumentMut = text.parse().unwrap();
        return serde_json::to_value(toml_to_json(table.as_item())).unwrap();
    }
    jsonc_parser::parse_to_serde_value(text, &Default::default()).unwrap()
}

fn toml_to_json(item: &toml_edit::Item) -> Value {
    match item {
        toml_edit::Item::None => Value::Null,
        toml_edit::Item::Value(value) => toml_value(value),
        toml_edit::Item::Table(table) => Value::Object(table.iter().map(|(key, item)| (key.to_owned(), toml_to_json(item))).collect()),
        toml_edit::Item::ArrayOfTables(tables) => Value::Array(tables.iter().map(|table| Value::Object(table.iter().map(|(key, item)| (key.to_owned(), toml_to_json(item))).collect())).collect()),
    }
}

fn toml_value(value: &toml_edit::Value) -> Value {
    match value {
        toml_edit::Value::String(text) => Value::from(text.value().as_str()),
        toml_edit::Value::Integer(number) => Value::from(*number.value()),
        toml_edit::Value::Float(number) => Value::from(*number.value()),
        toml_edit::Value::Boolean(flag) => Value::from(*flag.value()),
        toml_edit::Value::Datetime(time) => Value::from(time.value().to_string()),
        toml_edit::Value::Array(items) => Value::Array(items.iter().map(toml_value).collect()),
        toml_edit::Value::InlineTable(table) => Value::Object(table.iter().map(|(key, value)| (key.to_owned(), toml_value(value))).collect()),
    }
}

/// Our entry in a file's value, wherever the client keeps it.
fn entry(client: ClientId, value: &Value) -> Option<Value> {
    let container = match client {
        ClientId::Codex => "mcp_servers",
        ClientId::Opencode => "mcp",
        ClientId::VsCode => "servers",
        _ => "mcpServers",
    };
    value.get(container)?.get("vox-nubis").cloned()
}

fn without_entry(client: ClientId, mut value: Value) -> Value {
    for container in ["mcp_servers", "mcp", "servers", "mcpServers"] {
        if let Some(servers) = value.get_mut(container).and_then(Value::as_object_mut) {
            servers.remove("vox-nubis");
        }
    }
    let _ = client;
    value
}

#[test]
fn adding_touches_only_our_entry_and_removing_gives_the_file_back_as_it_was() {
    for (client, name) in SAMPLES {
        let original = fixture(name);
        assert_eq!(clients::state_of_text(*client, &original, &ours()), Ok(State::NotAdded), "{name}");
        let added = clients::added_text(*client, &original, &ours()).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(clients::state_of_text(*client, &added, &ours()), Ok(State::Added), "{name}:\n{added}");
        // Everything else says what it said.
        let (before, after) = (value(*client, &original), value(*client, &added));
        let missing_servers = |value: &Value| { let mut value = value.clone(); for container in ["mcp_servers", "mcp", "servers", "mcpServers"] { if value.get(container).is_some_and(|servers| servers.as_object().is_some_and(serde_json::Map::is_empty)) { value.as_object_mut().unwrap().remove(container); } } value };
        assert_eq!(missing_servers(&without_entry(*client, after.clone())), missing_servers(&before), "{name}:\n{added}");
        // Comments stay, byte for byte.
        for line in original.lines().filter(|line| line.contains("//") && !line.contains("://") || line.contains("/*") || line.trim_start().starts_with('#')) {
            assert!(added.contains(line), "{name} lost {line:?}:\n{added}");
        }
        // Our entry, in the client's own shape.
        let ours_written = entry(*client, &after).unwrap_or_else(|| panic!("{name}: no entry\n{added}"));
        match client {
            ClientId::Opencode => {
                assert_eq!(ours_written["type"], "local", "{name}");
                assert_eq!(ours_written["command"], serde_json::json!(["/home/ann/.local/opt/vox-nubis/libexec/vox-nubis", "--mcp"]), "{name}");
                assert_eq!(ours_written["enabled"], true, "{name}");
            }
            _ => {
                assert_eq!(ours_written["command"], "/home/ann/.local/opt/vox-nubis/libexec/vox-nubis", "{name}");
                assert_eq!(ours_written["args"], serde_json::json!(["--mcp"]), "{name}");
            }
        }
        match client {
            ClientId::ClaudeCode => assert_eq!((ours_written["type"].as_str(), ours_written["env"].as_object().map(serde_json::Map::len)), (Some("stdio"), Some(0))),
            ClientId::VsCode => assert_eq!(ours_written["type"], "stdio"),
            _ => {}
        }
        // Removed again: the file as it was, where it had servers already; else with an empty object of them.
        let removed = clients::removed_text(*client, &added).unwrap().unwrap_or_else(|| panic!("{name}: nothing removed"));
        assert_eq!(clients::state_of_text(*client, &removed, &ours()), Ok(State::NotAdded), "{name}");
        if before.get(match client { ClientId::Codex => "mcp_servers", ClientId::Opencode => "mcp", ClientId::VsCode => "servers", _ => "mcpServers" }).is_some() {
            assert_eq!(removed, original, "{name}: not given back as it was");
        } else {
            assert_eq!(missing_servers(&value(*client, &removed)), before, "{name}:\n{removed}");
        }
        // Nothing to remove twice.
        assert_eq!(clients::removed_text(*client, &removed).unwrap(), None, "{name}");
    }
}

#[test]
fn the_indentation_of_the_file_is_kept() {
    let added = clients::added_text(ClientId::Opencode, &fixture("opencode.jsonc"), &ours()).unwrap();
    assert!(added.contains("\n\t\t\"vox-nubis\": {\n\t\t\t\"type\": \"local\","), "{added}");
    let added = clients::added_text(ClientId::ClaudeDesktop, &fixture("claude-desktop.json"), &ours()).unwrap();
    assert!(added.contains("\n    \"vox-nubis\": {\n      \"command\":"), "{added}");
    let added = clients::added_text(ClientId::Codex, &fixture("codex-current.toml"), &ours()).unwrap();
    assert!(added.contains("\n[mcp_servers.vox-nubis]\ncommand = \"/home/ann/.local/opt/vox-nubis/libexec/vox-nubis\"\nargs = [\"--mcp\"]\n"), "{added}");
    assert!(!added.contains("[mcp_servers]\n"), "no table of its own for mcp_servers:\n{added}");
}

#[test]
fn an_entry_with_another_program_is_an_old_path_and_add_puts_ours_in_its_place() {
    let moved = Program::new("/opt/old-place/vox-nubis", &["--mcp"]);
    for (client, name) in SAMPLES {
        let with_old = clients::added_text(*client, &fixture(name), &moved).unwrap();
        assert_eq!(clients::state_of_text(*client, &with_old, &ours()), Ok(State::OldPath { command: "/opt/old-place/vox-nubis --mcp".into() }), "{name}");
        let updated = clients::added_text(*client, &with_old, &ours()).unwrap();
        assert_eq!(clients::state_of_text(*client, &updated, &ours()), Ok(State::Added), "{name}");
        assert_eq!(updated.matches("vox-nubis\"").count() + updated.matches("mcp_servers.vox-nubis]").count(), with_old.matches("vox-nubis\"").count() + with_old.matches("mcp_servers.vox-nubis]").count(), "{name}: one entry");
    }
    // An entry the person gave more keys keeps them: only the command is put right.
    let codex = "[mcp_servers.vox-nubis]\ncommand = \"/opt/old-place/vox-nubis\" # moved\nargs = [\"--mcp\"]\nstartup_timeout_sec = 30\n\n[mcp_servers.vox-nubis.env]\nRUST_LOG = \"info\"\n";
    let updated = clients::added_text(ClientId::Codex, codex, &ours()).unwrap();
    assert_eq!(updated, codex.replace("/opt/old-place/vox-nubis", "/home/ann/.local/opt/vox-nubis/libexec/vox-nubis"));
    let gemini = "{\n  \"mcpServers\": {\n    \"vox-nubis\": {\n      \"command\": \"/opt/old-place/vox-nubis\",\n      \"args\": [\"--mcp\"],\n      \"timeout\": 30000 // slow\n    }\n  }\n}\n";
    let updated = clients::added_text(ClientId::Gemini, gemini, &ours()).unwrap();
    assert_eq!(updated, gemini.replace("/opt/old-place/vox-nubis", "/home/ann/.local/opt/vox-nubis/libexec/vox-nubis"));
    // Another program by its arguments (the Flatpak's): not ours.
    let flatpak = Program::new("flatpak", &["run", "dev.hviid.VoxNubis", "--mcp"]);
    let text = clients::added_text(ClientId::Cursor, "", &flatpak).unwrap();
    assert!(matches!(clients::state_of_text(ClientId::Cursor, &text, &ours()), Ok(State::OldPath { .. })));
    assert_eq!(clients::state_of_text(ClientId::Cursor, &text, &flatpak), Ok(State::Added));
}

#[test]
fn a_file_a_client_cannot_read_is_left_alone() {
    // Comments in a file read as strict JSON, and servers that are not an object: an error, never a change.
    let commented = "{\n  // mine\n  \"mcpServers\": {}\n}\n";
    assert!(clients::added_text(ClientId::ClaudeCode, commented, &ours()).is_err());
    assert!(clients::state_of_text(ClientId::ClaudeDesktop, commented, &ours()).is_err());
    assert!(clients::added_text(ClientId::Gemini, commented, &ours()).is_ok(), "Gemini reads comments");
    assert!(clients::added_text(ClientId::Cursor, "{\"mcpServers\": []}", &ours()).unwrap_err().to_string().contains("mcpServers"));
    assert!(clients::added_text(ClientId::Codex, "mcp_servers = 3\n", &ours()).is_err());
    assert!(clients::added_text(ClientId::Codex, "[broken\n", &ours()).is_err());
    assert!(clients::added_text(ClientId::VsCode, "[]", &ours()).is_err());
    // An empty or missing file gets the entry alone.
    let made = clients::added_text(ClientId::ClaudeDesktop, "", &ours()).unwrap();
    assert_eq!(made, "{\n  \"mcpServers\": {\n    \"vox-nubis\": {\n      \"command\": \"/home/ann/.local/opt/vox-nubis/libexec/vox-nubis\",\n      \"args\": [\"--mcp\"]\n    }\n  }\n}\n");
    assert_eq!(clients::snippet(ClientId::Codex, &ours()), "[mcp_servers.vox-nubis]\ncommand = \"/home/ann/.local/opt/vox-nubis/libexec/vox-nubis\"\nargs = [\"--mcp\"]\n");
}

/// A home folder of its own for a test, made empty.
fn home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("vox-mcp-clients-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    home
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
#[cfg(unix)]
fn the_files_are_found_backed_up_and_changed_with_their_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let home = home("files");
    // Codex with its file, Cursor with its folder alone, opencode with its .jsonc, Claude Code by its folder.
    fs::create_dir_all(home.join(".codex")).unwrap();
    fs::write(home.join(".codex/config.toml"), fixture("codex-current.toml")).unwrap();
    fs::set_permissions(home.join(".codex/config.toml"), fs::Permissions::from_mode(0o600)).unwrap();
    fs::create_dir_all(home.join(".cursor")).unwrap();
    fs::create_dir_all(home.join(".config/opencode")).unwrap();
    fs::write(home.join(".config/opencode/opencode.jsonc"), fixture("opencode.jsonc")).unwrap();
    fs::create_dir_all(home.join(".claude")).unwrap();
    let found = clients::found(&home, Platform::Linux, &ours());
    let listed: Vec<(ClientId, &Path, Option<&State>)> = found.iter().map(|found| (found.client, found.path.strip_prefix(&home).unwrap(), found.state.as_ref().ok())).collect();
    assert_eq!(
        listed,
        [
            (ClientId::ClaudeCode, Path::new(".claude.json"), Some(&State::NotAdded)),
            (ClientId::Codex, Path::new(".codex/config.toml"), Some(&State::NotAdded)),
            (ClientId::Opencode, Path::new(".config/opencode/opencode.jsonc"), Some(&State::NotAdded)),
            (ClientId::Cursor, Path::new(".cursor/mcp.json"), Some(&State::NotAdded)),
        ]
    );
    // Codex: added, the old text in the backup with the file's permissions, nothing left beside it.
    let codex = home.join(".codex/config.toml");
    clients::add(ClientId::Codex, &codex, &ours(), None).unwrap();
    assert_eq!(clients::state(ClientId::Codex, &codex, &ours()), Ok(State::Added));
    let backup = home.join(".codex/config.toml.vox-nubis-backup");
    assert_eq!(fs::read_to_string(&backup).unwrap(), fixture("codex-current.toml"));
    assert_eq!((mode(&codex), mode(&backup)), (0o600, 0o600));
    assert!(!home.join(".codex/config.toml.vox-nubis-new").exists());
    clients::remove(ClientId::Codex, &codex, None).unwrap();
    assert_eq!(fs::read_to_string(&codex).unwrap(), fixture("codex-current.toml"));
    assert_eq!(clients::state(ClientId::Codex, &codex, &ours()), Ok(State::NotAdded));
    // Cursor: the file made, no backup of a file that was not there; removed, nothing more to do.
    let cursor = home.join(".cursor/mcp.json");
    clients::add(ClientId::Cursor, &cursor, &ours(), None).unwrap();
    assert!(!home.join(".cursor/mcp.json.vox-nubis-backup").exists());
    assert_eq!(mode(&cursor), 0o600);
    clients::remove(ClientId::Cursor, &cursor, None).unwrap();
    clients::remove(ClientId::Cursor, &cursor, None).unwrap();
    assert_eq!(clients::state(ClientId::Cursor, &cursor, &ours()), Ok(State::NotAdded));
    // A file behind a link: the file it names is changed, the link kept.
    let dotfiles = home.join("dotfiles");
    fs::create_dir_all(&dotfiles).unwrap();
    fs::write(dotfiles.join("claude.json"), fixture("claude-code.json")).unwrap();
    std::os::unix::fs::symlink(dotfiles.join("claude.json"), home.join(".claude.json")).unwrap();
    clients::add(ClientId::ClaudeCode, &home.join(".claude.json"), &ours(), None).unwrap();
    assert!(home.join(".claude.json").is_symlink());
    assert_eq!(clients::state(ClientId::ClaudeCode, &dotfiles.join("claude.json"), &ours()), Ok(State::Added));
    assert_eq!(fs::read_to_string(dotfiles.join("claude.json.vox-nubis-backup")).unwrap(), fixture("claude-code.json"));
    // The backup in a folder of the app's own (the Flatpak's, for a file the file chooser gave).
    let own = home.join("app-data/backups");
    clients::remove(ClientId::ClaudeCode, &home.join(".claude.json"), Some(&own)).unwrap();
    assert!(own.join("claude.json.vox-nubis-backup").exists());
    // A file that cannot be read is said so, and left.
    fs::write(home.join(".cursor/mcp.json"), "{ not json").unwrap();
    assert!(clients::add(ClientId::Cursor, &cursor, &ours(), None).is_err());
    assert_eq!(fs::read_to_string(&cursor).unwrap(), "{ not json");
    fs::remove_dir_all(&home).unwrap();
}

#[test]
#[cfg(unix)]
fn a_program_reached_through_a_link_is_the_same_program() {
    let home = home("links");
    let real = home.join("libexec-vox-nubis");
    fs::write(&real, "#!/bin/sh\n").unwrap();
    std::os::unix::fs::symlink(&real, home.join("vox-nubis")).unwrap();
    let ours = Program::new(real.to_string_lossy(), &["--mcp"]);
    let linked = clients::added_text(ClientId::Gemini, "", &Program::new(home.join("vox-nubis").to_string_lossy(), &["--mcp"])).unwrap();
    assert_eq!(clients::state_of_text(ClientId::Gemini, &linked, &ours), Ok(State::Added));
    fs::remove_dir_all(&home).unwrap();
}

/// The Mac app's entitlements name exactly the files the core changes, each with its backup and new text.
#[test]
fn the_mac_apps_entitlements_name_each_clients_files() {
    let plist = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mac/Config/VoxNubis.entitlements")).unwrap();
    let key = "<key>com.apple.security.temporary-exception.files.home-relative-path.read-write</key>";
    let after = &plist[plist.find(key).expect("the entitlement is there") + key.len()..];
    let array = &after[..after.find("</array>").unwrap()];
    let listed: Vec<String> = array.split("<string>").skip(1).map(|item| item[..item.find("</string>").unwrap()].replace("&amp;", "&")).collect();
    assert_eq!(listed, clients::entitlement_paths());
}
