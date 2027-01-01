//! Tells the user something when no page of Lyracord can: `launch` often runs without a terminal.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

#[cfg(target_os = "macos")]
use lyracord_guard::BACKGROUND;

/// How long a process that is about to end waits for the desktop.
const PATIENCE: Duration = Duration::from_secs(2);

/// Prints the text and shows it as a desktop notification. Does not wait: a desktop that does not answer
/// must not keep Discord from starting. This process stays while Discord runs, which is time enough.
pub fn show(title: &'static str, text: &str) {
    eprintln!("note: {title}. {text}");
    drop(send(title, text));
}

/// Shows a desktop notification from a process that ends next.
pub fn show_last(title: &'static str, text: &str) {
    // An error means that the desktop has answered, or that it will not.
    let _ = send(title, text).recv_timeout(PATIENCE);
}

/// Something comes, or the sender is gone, when the desktop has answered.
#[cfg(target_os = "linux")]
fn send(title: &'static str, text: &str) -> Receiver<()> {
    let text = text.to_owned();
    let (answer, answered) = channel();
    std::thread::spawn(move || {
        let shown = notify_rust::Notification::new()
            .appname("Lyracord")
            .summary(title)
            .body(&text)
            .timeout(notify_rust::Timeout::Never)
            .show();
        if let Err(error) = shown {
            eprintln!("note: the desktop shows no notification: {error}");
        }
        drop(answer);
    });
    answered
}

/// macOS only lets an application with a permission show a notification, so this is a small window. It waits for
/// nobody.
#[cfg(target_os = "macos")]
fn send(title: &'static str, text: &str) -> Receiver<()> {
    if std::env::var_os(BACKGROUND).is_some() {
        eprintln!("notice: {title}. {text}");
    } else if let Err(error) = lyracord_macos::show_notice(title, text) {
        eprintln!("note: macOS shows no notice: {error}");
    }
    channel().1
}
