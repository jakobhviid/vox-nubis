//! The app's `AdwApplication`, for one thing GTK's own does not do: putting the desktop's search provider on the bus
//! (`crate::search_provider`) as the app registers there, before it takes its name. A search that started the app is
//! delivered as soon as the name is taken, so an object put there later (at startup) would not be found by it.

use adw::subclass::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Application {
        registrations: RefCell<Vec<gio::RegistrationId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Application {
        const NAME: &'static str = "VoxNubisApplication";
        type Type = super::Application;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for Application {}

    impl ApplicationImpl for Application {
        fn dbus_register(&self, connection: &gio::DBusConnection, object_path: &str) -> Result<(), glib::Error> {
            self.parent_dbus_register(connection, object_path)?;
            *self.registrations.borrow_mut() = crate::search_provider::export(connection);
            Ok(())
        }

        fn dbus_unregister(&self, connection: &gio::DBusConnection, object_path: &str) {
            for registration in self.registrations.take() {
                let _ = connection.unregister_object(registration);
            }
            self.parent_dbus_unregister(connection, object_path);
        }
    }

    impl GtkApplicationImpl for Application {}
    impl AdwApplicationImpl for Application {}
}

glib::wrapper! {
    pub struct Application(ObjectSubclass<imp::Application>)
        @extends adw::Application, gtk::Application, gio::Application,
        @implements gio::ActionGroup, gio::ActionMap;
}

impl Application {
    pub fn new(id: &str, flags: gio::ApplicationFlags) -> Self {
        glib::Object::builder().property("application-id", id).property("flags", flags).build()
    }
}
