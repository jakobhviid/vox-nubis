//! Vox Nubis's window on GNOME, GTK 4 and libadwaita over `vox-core`. So far a placeholder that proves the toolchain
//! and carries the About window with the non-affiliation notice (ROADMAP.md, M2, has what comes).

use adw::prelude::*;
use gtk::{gio, glib};
use vox_core::product;

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(product::APP_ID).build();
    app.connect_activate(build_window);
    app.run()
}

fn build_window(app: &adw::Application) {
    let about = gio::SimpleAction::new("about", None);
    about.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, _| show_about(&app)
    ));
    app.add_action(&about);

    let menu = gio::Menu::new();
    menu.append(Some(&format!("About {}", product::NAME)), Some("app.about"));
    let header = adw::HeaderBar::new();
    header.pack_end(&gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).build());

    let status = adw::StatusPage::builder()
        .icon_name("user-available-symbolic")
        .title(product::NAME)
        .description("Nextcloud Talk, native on GNOME. Nothing to talk with yet: this is the first stone.")
        .build();

    let content = adw::ToolbarView::new();
    content.add_top_bar(&header);
    content.set_content(Some(&status));

    adw::ApplicationWindow::builder()
        .application(app)
        .title(product::NAME)
        .default_width(900)
        .default_height(640)
        .content(&content)
        .build()
        .present();
}

fn show_about(app: &adw::Application) {
    let dialog = adw::AboutDialog::builder()
        .application_name(product::NAME)
        .application_icon(product::APP_ID)
        .developer_name("Jakob Hviid")
        .version(env!("CARGO_PKG_VERSION"))
        .website(env!("CARGO_PKG_HOMEPAGE"))
        .issue_url(concat!(env!("CARGO_PKG_REPOSITORY"), "/issues"))
        .license_type(gtk::License::MitX11)
        .comments(product::NOTICE)
        .build();
    dialog.present(app.active_window().as_ref());
}
