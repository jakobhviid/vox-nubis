//! Preferences, AI Agents (DESIGN.md, "Sign-in and preferences"; `crate::mcp`): whether AI agents the person runs on
//! this computer may use Vox Nubis, off by default; once on, what they may do (Allow Using the Window and Allow Acting
//! for You, each off by default), the agents on this computer with Add and Remove for each
//! (`vox_core::mcp::clients`), how to connect one by hand, and what each agent did in this run. Reading has no switch
//! of its own: it comes with the main one, and a switch that only repeated it would do nothing (GNOME's guidelines).

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use vox_core::i18n::{fill, tr, tr_n};
use vox_core::mcp::activity::{self, Outcome};
use vox_core::mcp::clients::{self, ClientId, Platform, State};
use vox_core::settings_rows::SettingId;

use crate::preferences::searchable;
use crate::tasks;
use crate::window::Window;

/// How many of an agent's calls the page lists, the newest.
const CALLS_SHOWN: usize = 30;

pub fn page(window: &Rc<Window>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let settings = window.store.settings();
    let on = settings.ai_agents;

    let main = adw::PreferencesGroup::new();
    let switch = searchable(
        adw::SwitchRow::builder()
            // Translators: the line under Let AI Agents Use Vox Nubis in Preferences, AI Agents. Claude Code is an AI
            // agent's name: keep it. MCP is the Model Context Protocol: keep it.
            .subtitle(tr("An AI agent you run on this computer, Claude Code for one, can read your conversations through MCP: their messages, threads, participants and shared files, without marking anything read. Sensitive conversations stay hidden from it."))
            .active(on)
            .build(),
        SettingId::AiAgents,
    );
    main.add(&switch);
    page.add(&main);

    // Translators: a heading in Preferences, AI Agents, over the switches for what an AI agent may do. A verb.
    let allow = adw::PreferencesGroup::builder().title(tr("Allow")).visible(on).build();
    let interface = searchable(
        adw::SwitchRow::builder()
            // Translators: the line under Allow Using the Window in Preferences, AI Agents.
            .subtitle(tr("Open conversations and Preferences, see the list as the sidebar shows it, take pictures of Vox Nubis's windows and read its log"))
            .active(settings.ai_agents_interface)
            .build(),
        SettingId::AiAgentsInterface,
    );
    interface.connect_active_notify(glib::clone!(
        #[weak]
        window,
        move |row| {
            let mut settings = window.store.settings();
            settings.ai_agents_interface = row.is_active();
            let _ = window.store.save_settings(&settings);
        }
    ));
    allow.add(&interface);
    let act = searchable(
        adw::SwitchRow::builder()
            // Translators: the line under Allow Acting for You in Preferences, AI Agents. It says what an AI agent may
            // then do, and the risk: words in other people's messages can steer an agent that reads them.
            .subtitle(tr("Send messages, each shown to you first to send or cancel; react, mark conversations read or unread, set your status (Do Not Disturb asked about first) and change some settings. Words in others' messages can steer an agent that reads them, even into sending what it read elsewhere."))
            .active(settings.ai_agents_act)
            .build(),
        SettingId::AiAgentsAct,
    );
    act.connect_active_notify(glib::clone!(
        #[weak]
        window,
        move |row| {
            let mut settings = window.store.settings();
            settings.ai_agents_act = row.is_active();
            let _ = window.store.save_settings(&settings);
        }
    ));
    allow.add(&act);
    page.add(&allow);

    let allowed = adw::PreferencesGroup::builder()
        // Translators: a heading in Preferences, AI Agents, over what the person allowed AI agents to do without asking.
        .title(tr("Allowed Without Asking"))
        // Translators: under Allowed Without Asking in Preferences, AI Agents.
        .description(tr("What you chose Always Allow for. Take it back, and the agent asks again."))
        .visible(on)
        .build();
    let allowed_rows: Rc<RefCell<Vec<gtk::Widget>>> = Rc::default();
    show_allowed(window, &allowed, &allowed_rows);
    page.add(&allowed);

    let connect = adw::PreferencesGroup::builder()
        // Translators: a heading in Preferences, AI Agents, over the commands that connect an AI agent to Vox Nubis.
        .title(tr("Connect an Agent"))
        // Translators: under Connect an Agent in Preferences, AI Agents. MCP is the Model Context Protocol, by which AI
        // agents use apps: keep the name.
        .description(tr("An agent starts Vox Nubis's MCP server with this command, which reaches Vox Nubis while AI agents are on."))
        .visible(on)
        .build();
    let program = crate::mcp::program();
    let command = program.line();
    for (title, text) in [
        // Translators: a row in Preferences, AI Agents, over the command that adds Vox Nubis to the AI agent Claude
        // Code: the agent's name, kept as it is.
        (tr("Claude Code"), clients::add_command(ClientId::ClaudeCode, &program).unwrap_or_default()),
        // Translators: a row in Preferences, AI Agents, over the command any other AI agent that speaks MCP (the Model
        // Context Protocol) starts.
        (tr("Any MCP Client"), command),
    ] {
        let row = adw::ActionRow::builder().title(title).subtitle(glib::markup_escape_text(&text)).subtitle_selectable(true).css_classes(["property", "monospace"]).build();
        // Translators: the tooltip of a button that copies a command to the clipboard, in Preferences, AI Agents.
        let copy = gtk::Button::builder().icon_name("edit-copy-symbolic").tooltip_text(tr("Copy")).valign(gtk::Align::Center).css_classes(["flat"]).build();
        copy.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |button| {
                button.clipboard().set_text(&text);
                // Translators: a brief message once a command was copied, in Preferences, AI Agents.
                crate::preferences::toast(&window, tr("Command copied"));
            }
        ));
        row.add_suffix(&copy);
        connect.add(&row);
    }
    let agents = clients_group(window);
    agents.set_visible(on);
    page.add(&agents);
    page.add(&connect);

    let activity_group = adw::PreferencesGroup::builder()
        // Translators: a heading in Preferences, AI Agents, over the list of what each AI agent did.
        .title(tr("Activity"))
        // Translators: under Activity in Preferences, AI Agents.
        .description(tr("What each agent did since Vox Nubis started, the newest first. Kept only until it quits."))
        .visible(on)
        .build();
    let shown: Rc<RefCell<Vec<gtk::Widget>>> = Rc::default();
    page.add(&activity_group);
    show_activity(&activity_group, &shown);
    let generation = std::cell::Cell::new(activity::generation());
    let weak_group = activity_group.downgrade();
    let (weak_allowed, weak_window) = (allowed.downgrade(), Rc::downgrade(window));
    let allowances = RefCell::new(settings.ai_agents_allowed.clone());
    crate::mcp::watch(move || {
        let Some(group) = weak_group.upgrade() else { return false };
        let now = activity::generation();
        if generation.replace(now) != now {
            show_activity(&group, &shown);
        }
        // An Always Allow answered while the page is open shows here at once.
        if let (Some(allowed), Some(window)) = (weak_allowed.upgrade(), weak_window.upgrade()) {
            let now = window.store.settings().ai_agents_allowed;
            if *allowances.borrow() != now {
                allowances.replace(now);
                show_allowed(&window, &allowed, &allowed_rows);
            }
        }
        true
    });

    switch.connect_active_notify(glib::clone!(
        #[weak]
        window,
        #[weak]
        allow,
        #[weak]
        connect,
        #[weak]
        agents,
        #[weak]
        activity_group,
        #[weak]
        allowed,
        move |switch| {
            let on = switch.is_active();
            let mut settings = window.store.settings();
            settings.ai_agents = on;
            let _ = window.store.save_settings(&settings);
            crate::mcp::sync();
            for group in [&allow, &allowed, &agents, &connect, &activity_group] {
                group.set_visible(on);
            }
        }
    ));
    page
}

/// What the person allowed agents for good (`Settings::ai_agents_allowed`) in `group`, in place of the rows shown
/// before (`shown`): each agent's name over what it may do, with Take Back.
fn show_allowed(window: &Rc<Window>, group: &adw::PreferencesGroup, shown: &Rc<RefCell<Vec<gtk::Widget>>>) {
    for row in shown.borrow_mut().drain(..) {
        group.remove(&row);
    }
    let allowances = window.store.settings().ai_agents_allowed;
    if allowances.is_empty() {
        // Translators: in Preferences, AI Agents, under Allowed Without Asking, while nothing is allowed.
        let none = adw::ActionRow::builder().title(tr("Nothing yet")).css_classes(["dim-label"]).build();
        group.add(&none);
        shown.borrow_mut().push(none.upcast());
        return;
    }
    for allowance in allowances {
        let row = adw::ActionRow::builder().title(glib::markup_escape_text(&allowance.agent)).subtitle(vox_core::mcp::act::allowance_words(&allowance.action)).build();
        // Translators: the button beside something an AI agent was allowed to do without asking, in Preferences, AI
        // Agents: the agent asks again after it.
        let take_back = gtk::Button::builder().label(tr("Take Back")).valign(gtk::Align::Center).build();
        take_back.connect_clicked(glib::clone!(
            #[weak]
            window,
            #[weak]
            group,
            #[strong]
            shown,
            move |_| {
                let mut settings = window.store.settings();
                if settings.revoke_agent(&allowance) {
                    let _ = window.store.save_settings(&settings);
                    log::info!("AI agents: the person took back an allowance");
                }
                show_allowed(&window, &group, &shown);
            }
        ));
        row.add_suffix(&take_back);
        group.add(&row);
        shown.borrow_mut().push(row.upcast());
    }
}

/// The agents of this run in `group`, in place of those shown before (`shown`).
fn show_activity(group: &adw::PreferencesGroup, shown: &Rc<RefCell<Vec<gtk::Widget>>>) {
    // The agents opened stay open as the list is drawn again.
    let mut expanded = Vec::new();
    for row in shown.borrow_mut().drain(..) {
        if row.downcast_ref::<adw::ExpanderRow>().is_some_and(adw::ExpanderRow::is_expanded) {
            expanded.push(row.widget_name().to_string());
        }
        group.remove(&row);
    }
    let agents = activity::agents();
    let connected = agents.iter().filter(|agent| agent.connected).count();
    // Translators: a row in Preferences, AI Agents, saying how many AI agents are connected to Vox Nubis now.
    let status = adw::ActionRow::builder().title(tr("Connected Now")).css_classes(["property"]).build();
    status.set_subtitle(&match connected {
        // Translators: under Connected Now in Preferences, AI Agents: no AI agent is connected.
        0 => tr("None").to_owned(),
        // Translators: under Connected Now in Preferences, AI Agents: how many AI agents are connected. {count} is the
        // number.
        count => fill(tr_n("{count} agent", "{count} agents", count as u64), &[("count", &count.to_string())]),
    });
    group.add(&status);
    shown.borrow_mut().push(status.upcast());
    if agents.is_empty() {
        // Translators: in Preferences, AI Agents, under Activity, while no AI agent has connected since Vox Nubis
        // started.
        let none = adw::ActionRow::builder().title(tr("No agent has used Vox Nubis yet")).css_classes(["dim-label"]).build();
        group.add(&none);
        shown.borrow_mut().push(none.upcast());
        return;
    }
    for agent in agents {
        // Translators: in Preferences, AI Agents, an AI agent that has not said its name.
        let name = if agent.name.is_empty() { tr("Unnamed Agent").to_owned() } else { agent.name.clone() };
        let calls = fill(
            // Translators: in Preferences, AI Agents, how many tools an AI agent called. {count} is the number.
            tr_n("{count} call", "{count} calls", agent.total_calls),
            &[("count", &agent.total_calls.to_string())],
        );
        let since = crate::util::clock(agent.connected_at);
        let subtitle = if agent.connected {
            // Translators: under an AI agent's name in Preferences, AI Agents: connected since a time ({time}, as
            // 14:05), and how many calls it made ({calls}, as "3 calls").
            fill(tr("Connected since {time} · {calls}"), &[("time", &since), ("calls", &calls)])
        } else {
            // Translators: under an AI agent's name in Preferences, AI Agents: it came at {time} and has left; {calls}
            // as "3 calls".
            fill(tr("Came at {time}, left · {calls}"), &[("time", &since), ("calls", &calls)])
        };
        let key = format!("agent-{}", agent.id);
        let row = adw::ExpanderRow::builder().title(glib::markup_escape_text(&name)).subtitle(subtitle).expanded(expanded.contains(&key)).name(key).build();
        for call in agent.calls.iter().rev().take(CALLS_SHOWN) {
            let line = adw::ActionRow::builder().title(&call.tool).subtitle(crate::util::clock(call.at)).build();
            let outcome = match call.outcome {
                Outcome::Done => None,
                // Translators: beside a call in Preferences, AI Agents: the app is still running it.
                Outcome::Running => Some(tr("Running")),
                // Translators: beside a call in Preferences, AI Agents: the tool could not do what it was asked.
                Outcome::Failed => Some(tr("Failed")),
                // Translators: beside a call in Preferences, AI Agents: a switch on the page kept the tool from the agent.
                Outcome::Refused => Some(tr("Refused")),
                // Translators: beside a call in Preferences, AI Agents: the person said Cancel to the message the agent
                // asked to send, or did not answer, and nothing was sent.
                Outcome::Declined => Some(tr("Declined")),
            };
            if let Some(outcome) = outcome {
                line.add_suffix(&gtk::Label::builder().label(outcome).css_classes(["dim-label"]).build());
            }
            row.add_row(&line);
        }
        group.add(&row);
        shown.borrow_mut().push(row.upcast());
    }
}

/// Agents on This Computer: each AI agent found here, whether it has Vox Nubis, with Add, Update or Remove; in the
/// Flatpak, which cannot reach their files, each agent with its own command to copy and a file to choose instead.
fn clients_group(window: &Rc<Window>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        // Translators: a heading in Preferences, AI Agents, over the AI agents found on this computer (Claude Code,
        // Codex...), each with Add or Remove.
        .title(tr("Agents on This Computer"))
        .build();
    if vox_linux::autostart::sandboxed() {
        // Translators: under Agents on This Computer in Preferences, AI Agents, in the Flatpak, whose sandbox keeps
        // Vox Nubis out of the agents' settings files.
        group.set_description(Some(tr("Vox Nubis's sandbox keeps it out of agents' settings. Add it with an agent's own command, or choose the agent's settings file for Vox Nubis to change.")));
        for client in clients::CLIENTS {
            group.add(&sandboxed_row(window, client));
        }
        return group;
    }
    // Translators: under Agents on This Computer in Preferences, AI Agents.
    group.set_description(Some(tr("Vox Nubis adds itself to an agent's own settings, or takes itself out, and changes nothing else there. A copy of the file is kept beside it first. An agent reads its settings when it starts.")));
    let shown: Rc<RefCell<Vec<gtk::Widget>>> = Rc::default();
    show_clients(window, &group, &shown);
    group
}

/// The agents found, in place of those shown before (`shown`).
fn show_clients(window: &Rc<Window>, group: &adw::PreferencesGroup, shown: &Rc<RefCell<Vec<gtk::Widget>>>) {
    for row in shown.borrow_mut().drain(..) {
        group.remove(&row);
    }
    let program = crate::mcp::program();
    let found = clients::found(&glib::home_dir(), Platform::Linux, &program);
    if found.is_empty() {
        // Translators: in Preferences, AI Agents, under Agents on This Computer, when none of the AI agents Vox Nubis
        // knows is on this computer.
        let none = adw::ActionRow::builder().title(tr("No agent Vox Nubis knows is on this computer")).css_classes(["dim-label"]).build();
        group.add(&none);
        shown.borrow_mut().push(none.upcast());
        return;
    }
    for found in found {
        let row = adw::ActionRow::builder().title(found.client.name()).tooltip_text(found.path.display().to_string()).build();
        let mut actions: Vec<(&'static str, bool)> = Vec::new();
        match &found.state {
            Ok(State::NotAdded) => {
                // Translators: under an AI agent's name in Preferences, AI Agents: Vox Nubis is not in its settings.
                row.set_subtitle(tr("Not added"));
                // Translators: a button in Preferences, AI Agents, that adds Vox Nubis to an AI agent's settings.
                actions.push((tr("Add"), true));
            }
            Ok(State::Added) => {
                // Translators: under an AI agent's name in Preferences, AI Agents: Vox Nubis is in its settings.
                row.set_subtitle(tr("Added"));
                // Translators: a button in Preferences, AI Agents, that takes Vox Nubis out of an AI agent's settings.
                actions.push((tr("Remove"), false));
            }
            Ok(State::OldPath { command }) => {
                // Translators: under an AI agent's name in Preferences, AI Agents: Vox Nubis is in its settings, but
                // with a program that is not this one (Vox Nubis moved). {command} is the command written there.
                row.set_subtitle(&glib::markup_escape_text(&fill(tr("Added with an old path: {command}"), &[("command", command)])));
                // Translators: a button in Preferences, AI Agents, that puts this Vox Nubis in place of an old path in
                // an AI agent's settings.
                actions.push((tr("Update"), true));
                actions.push((tr("Remove"), false));
            }
            Err(error) => {
                // Translators: under an AI agent's name in Preferences, AI Agents, when its settings file cannot be
                // read; {error} says why, in English.
                row.set_subtitle(&glib::markup_escape_text(&fill(tr("Its settings cannot be read: {error}"), &[("error", &error.to_string())])));
            }
        }
        for (label, adds) in actions {
            let button = gtk::Button::builder().label(label).valign(gtk::Align::Center).build();
            let (client, path, program) = (found.client, found.path.clone(), program.clone());
            button.connect_clicked(glib::clone!(
                #[weak]
                window,
                #[weak]
                group,
                #[strong]
                shown,
                move |button| {
                    button.set_sensitive(false);
                    let (path, program) = (path.clone(), program.clone());
                    let shown = shown.clone();
                    tasks::run(
                        async move { tokio::task::spawn_blocking(move || if adds { clients::add(client, &path, &program, None) } else { clients::remove(client, &path, None) }).await.map_err(|error| error.to_string()) },
                        move |done| {
                            changed(&window, client, adds, done.and_then(|done| done.map_err(|error| error.to_string())));
                            show_clients(&window, &group, &shown);
                        },
                    );
                }
            ));
            row.add_suffix(&button);
        }
        group.add(&row);
        shown.borrow_mut().push(row.upcast());
    }
}

/// Says how a change to `client`'s settings went, in a toast.
fn changed(window: &Window, client: ClientId, added: bool, done: Result<(), String>) {
    let name = client.name();
    match done {
        Ok(()) => {
            log::info!("AI agents: Vox Nubis {} {name}'s settings", if added { "added to" } else { "removed from" });
            let words = if added {
                // Translators: a brief message in Preferences, AI Agents, once Vox Nubis is in an AI agent's settings;
                // {name} is the agent's (Codex).
                tr("Added to {name}")
            } else {
                // Translators: a brief message in Preferences, AI Agents, once Vox Nubis is out of an AI agent's
                // settings; {name} is the agent's.
                tr("Removed from {name}")
            };
            crate::preferences::toast(window, &fill(words, &[("name", &name)]));
        }
        Err(error) => {
            log::warn!("AI agents: {name}'s settings not changed: {error}");
            // Translators: a brief message in Preferences, AI Agents, when an AI agent's settings could not be changed;
            // {name} is the agent's, {error} says why, in English.
            crate::preferences::toast(window, &fill(tr("{name}'s settings were not changed: {error}"), &[("name", &name), ("error", &error)]));
        }
    }
}

/// An agent's row in the Flatpak: where its settings are, and a menu with its own commands to copy and a file to
/// choose (the file chooser's portal lends Vox Nubis that one file).
fn sandboxed_row(window: &Rc<Window>, client: ClientId) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(client.name()).subtitle(glib::markup_escape_text(&format!("~/{}", client.files(Platform::Linux)[0]))).build();
    let program = crate::mcp::program();
    let actions = gio::SimpleActionGroup::new();
    let menu = gio::Menu::new();
    let copies: Vec<(&str, String, &str)> = match clients::add_command(client, &program) {
        // Translators: an item in an AI agent's menu in Preferences, AI Agents (the Flatpak): copies the agent's own
        // command that adds Vox Nubis to it.
        Some(command) => vec![("copy-add", command, tr("Copy Command to Add"))],
        // Translators: an item in an AI agent's menu in Preferences, AI Agents (the Flatpak): copies the settings to
        // paste into the agent's settings file.
        None => vec![("copy-add", clients::snippet(client, &program), tr("Copy Settings to Add"))],
    };
    let copies = copies.into_iter().chain(clients::remove_command(client).map(|command| {
        // Translators: an item in an AI agent's menu in Preferences, AI Agents (the Flatpak): copies the agent's own
        // command that takes Vox Nubis out of it.
        ("copy-remove", command, tr("Copy Command to Remove"))
    }));
    for (name, text, label) in copies {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(glib::clone!(
            #[weak]
            window,
            #[weak]
            row,
            move |_, _| {
                row.clipboard().set_text(&text);
                crate::preferences::toast(&window, tr("Command copied"));
            }
        ));
        actions.add_action(&action);
        menu.append(Some(label), Some(&format!("client.{name}")));
    }
    let files = gio::Menu::new();
    // Translators: items in an AI agent's menu in Preferences, AI Agents (the Flatpak): choose the agent's settings file
    // in the file chooser, for Vox Nubis to add itself to it, or take itself out.
    for (name, label, adds) in [("add-file", tr("Add Through Its File…"), true), ("remove-file", tr("Remove Through Its File…"), false)] {
        let action = gio::SimpleAction::new(name, None);
        let program = program.clone();
        action.connect_activate(glib::clone!(
            #[weak]
            window,
            #[weak]
            row,
            move |_, _| choose_file(&window, &row, client, &program, adds)
        ));
        actions.add_action(&action);
        files.append(Some(label), Some(&format!("client.{name}")));
    }
    menu.append_section(None, &files);
    row.insert_action_group("client", Some(&actions));
    // Translators: the tooltip of an AI agent's menu button in Preferences, AI Agents (the Flatpak).
    let button = gtk::MenuButton::builder().icon_name("view-more-symbolic").menu_model(&menu).tooltip_text(tr("Ways to Add or Remove")).valign(gtk::Align::Center).css_classes(["flat"]).build();
    row.add_suffix(&button);
    row
}

/// The agent's settings file from the file chooser (its portal lends Vox Nubis that file alone), changed there; the
/// backup goes to Vox Nubis's own data folder, as nothing may be made beside the file.
fn choose_file(window: &Rc<Window>, row: &adw::ActionRow, client: ClientId, program: &clients::Program, adds: bool) {
    let name = client.name();
    let title = if adds {
        // Translators: the file chooser's title, choosing an AI agent's settings file to add Vox Nubis to; {name} is
        // the agent's.
        fill(tr("Add Vox Nubis to {name}'s Settings"), &[("name", &name)])
    } else {
        // Translators: the file chooser's title, choosing an AI agent's settings file to take Vox Nubis out of.
        fill(tr("Remove Vox Nubis from {name}'s Settings"), &[("name", &name)])
    };
    let dialog = gtk::FileDialog::builder().title(title).modal(true).initial_file(&gio::File::for_path(glib::home_dir().join(client.files(Platform::Linux)[0]))).build();
    let parent = row.root().and_downcast::<gtk::Window>();
    let (program, backups) = (program.clone(), window.store.data_folder().join("agent-backups"));
    dialog.open(parent.as_ref(), None::<&gio::Cancellable>, glib::clone!(
        #[weak]
        window,
        move |result| {
            let Ok(file) = result else { return };
            let Some(path) = file.path() else { return };
            tasks::run(
                async move { tokio::task::spawn_blocking(move || if adds { clients::add(client, &path, &program, Some(&backups)) } else { clients::remove(client, &path, Some(&backups)) }).await.map_err(|error| error.to_string()) },
                move |done| changed(&window, client, adds, done.and_then(|done| done.map_err(|error| error.to_string()))),
            );
        }
    ));
}
