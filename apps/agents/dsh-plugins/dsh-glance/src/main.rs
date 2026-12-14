pub mod auth;
pub mod config;
pub mod dsh_client;
pub mod retry;

use gtk4::prelude::*;

fn main() {
    let application = gtk4::Application::builder()
        .application_id("org.dsh.Glance")
        .build();

    application.connect_activate(|application| {
        let window = gtk4::ApplicationWindow::builder()
            .application(application)
            .title("dsh-glance")
            .default_width(800)
            .default_height(600)
            .build();

        window.present();
    });

    application.run();
}
