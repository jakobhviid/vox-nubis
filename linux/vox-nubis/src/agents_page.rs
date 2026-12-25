//! Preferences, AI Agents (DESIGN.md, "Sign-in and preferences"; `crate::mcp`): whether AI agents the person runs on
//! this computer may use Vox Nubis, off by default; once on, what they may do (Allow Using the Window, off by
//! default), how to connect one, and what each agent did in this run. Read and Act, the groups still to come, are not
//! shown until they are built: GNOME's guidelines leave out what cannot be used.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use vox_core::i18n::{fill, tr, tr_n};
use vox_core::mcp::activity::{self, Outcome};
use vox_core::settings_rows::SettingId;

use crate::preferences::searchable;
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
    page.add(&allow);

    let connect = adw::PreferencesGroup::builder()
        // Translators: a heading in Preferences, AI Agents, over the commands that connect an AI agent to Vox Nubis.
        .title(tr("Connect an Agent"))
        // Translators: under Connect an Agent in Preferences, AI Agents. MCP is the Model Context Protocol, by which AI
        // agents use apps: keep the name.
        .description(tr("An agent starts Vox Nubis's MCP server with this command, which reaches Vox Nubis while AI agents are on."))
        .visible(on)
        .build();
    let command = crate::mcp::command();
    for (title, text) in [
        // Translators: a row in Preferences, AI Agents, over the command that adds Vox Nubis to the AI agent Claude
        // Code: the agent's name, kept as it is.
        (tr("Claude Code"), format!("claude mcp add vox-nubis -- {command}")),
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
    crate::mcp::watch(move || {
        let Some(group) = weak_group.upgrade() else { return false };
        let now = activity::generation();
        if generation.replace(now) != now {
            show_activity(&group, &shown);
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
        activity_group,
        move |switch| {
            let on = switch.is_active();
            let mut settings = window.store.settings();
            settings.ai_agents = on;
            let _ = window.store.save_settings(&settings);
            crate::mcp::sync();
            for group in [&allow, &connect, &activity_group] {
                group.set_visible(on);
            }
        }
    ));
    page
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
