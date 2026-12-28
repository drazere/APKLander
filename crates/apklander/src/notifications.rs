// SPDX-License-Identifier: GPL-3.0-or-later
//! Shows Android's notifications with the desktop's own service for that, so that they look like all others there.

use std::{
    collections::HashMap,
    os::fd::OwnedFd,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
};

use zbus::{
    blocking::{Connection, Proxy},
    zvariant::Value,
};

use crate::{Result, files, launcher};

const SERVICE: &str = "org.freedesktop.Notifications";

/// The names of buttons are chosen by us, except for these two. The second one is an extension that several desktops
/// have, for typing an answer right in the notification.
const CLICK: &str = "default";
const REPLY: &str = "inline-reply";

/// Bytes of a picture.
const MAX_PICTURE: u64 = 256 * 256 * 4;

/// What happens in Android after a click.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    None,
    OpensScreen,
    InBackground,
    TakesReply,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Other,
    Message,
    Email,
    Call,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Urgency {
    Low,
    Normal,
    Critical,
}

#[derive(Debug)]
pub struct Notification {
    /// Chosen by the bridge.
    pub id: u32,
    /// Not worth a sound.
    pub quiet: bool,
    pub kind: Kind,
    pub urgency: Urgency,
    pub click: Effect,
    pub buttons: Vec<(Effect, String)>,
    pub package: String,
    pub app: String,
    pub title: String,
    pub text: String,
    pub picture: Option<Picture>,
}

/// RGBA, without padding.
#[derive(Debug)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: OwnedFd,
}

/// What the user or the desktop did.
#[derive(Debug, PartialEq)]
pub enum Reaction {
    /// Buttons count from 1, and 0 is the notification itself. The token allows a window to take the focus.
    Clicked {
        id: u32,
        button: u32,
        reply: String,
        token: Option<String>,
    },
    Dismissed {
        id: u32,
    },
    /// Whether the desktop plays sounds for notifications.
    HasSound(bool),
}

enum Job {
    Show(Box<Notification>, Option<PathBuf>),
    Remove(u32),
    RemoveAll,
}

/// Hands notifications to a thread of their own, because some desktops take a while to answer.
pub struct Notifier(mpsc::Sender<Job>);

impl Notifier {
    pub fn start(report: impl Fn(Reaction) + Clone + Send + 'static) -> Self {
        let (sender, jobs) = mpsc::channel();
        thread::spawn(move || {
            let mut desktop = match Desktop::connect(report) {
                Ok(desktop) => desktop,
                Err(error) => return eprintln!("apklander: can't show notifications: {error}"),
            };
            for job in jobs {
                if let Err(error) = desktop.work(job) {
                    eprintln!("apklander: can't show a notification: {error}");
                }
            }
        });
        Self(sender)
    }

    /// Also replaces one with the same number.
    pub fn show(&self, notification: Notification, icon: Option<PathBuf>) {
        let _ = self.0.send(Job::Show(Box::new(notification), icon));
    }

    pub fn remove(&self, id: u32) {
        let _ = self.0.send(Job::Remove(id));
    }

    pub fn remove_all(&self) {
        let _ = self.0.send(Job::RemoveAll);
    }
}

struct Shown {
    /// The bridge's number for it.
    id: u32,
    /// Many desktops close it then, which doesn't mean that the user has dismissed it.
    clicked: bool,
    /// The button that takes a typed answer.
    reply_button: u32,
    token: Option<String>,
}

/// By the desktop's number for each.
#[derive(Default)]
struct AllShown(HashMap<u32, Shown>);

impl AllShown {
    fn find(&self, id: u32) -> Option<u32> {
        self.0.iter().find(|(_, shown)| shown.id == id).map(|(&number, _)| number)
    }

    /// Something happened on the desktop.
    fn signal(&mut self, name: &str, number: u32, detail: Detail) -> Option<Reaction> {
        match (name, detail) {
            // This comes before the click.
            ("ActivationToken", Detail::Text(token)) => {
                self.0.get_mut(&number)?.token = Some(token);
                None
            }
            ("ActionInvoked", Detail::Text(action)) => {
                let button = if action == CLICK { 0 } else { action.parse().ok()? };
                let shown = self.0.get_mut(&number)?;
                shown.clicked = true;
                Some(Reaction::Clicked {
                    id: shown.id,
                    button,
                    reply: String::new(),
                    token: shown.token.take(),
                })
            }
            ("NotificationReplied", Detail::Text(reply)) => {
                let shown = self.0.get_mut(&number)?;
                shown.clicked = true;
                Some(Reaction::Clicked { id: shown.id, button: shown.reply_button, reply, token: None })
            }
            ("NotificationClosed", Detail::Number(reason)) => {
                let Shown { id, clicked, .. } = self.0.remove(&number)?;
                // Otherwise it has only disappeared after a while, and the app still has news.
                (reason == 2 && !clicked).then_some(Reaction::Dismissed { id })
            }
            _ => None,
        }
    }
}

enum Detail {
    Text(String),
    Number(u32),
}

struct Desktop<R> {
    service: Proxy<'static>,
    shown: Arc<Mutex<AllShown>>,
    has_sound: Option<bool>,
    report: R,
}

impl<R: Fn(Reaction) + Clone + Send + 'static> Desktop<R> {
    fn connect(report: R) -> Result<Self> {
        let service =
            Proxy::new(&Connection::session()?, SERVICE, "/org/freedesktop/Notifications", SERVICE)?;
        let shown = Arc::new(Mutex::new(AllShown::default()));
        let (signals, all) = (service.receive_all_signals()?, shown.clone());
        let tell = report.clone();
        thread::spawn(move || {
            for signal in signals {
                let header = signal.header();
                let Some(name) = header.member() else { continue };
                let body = signal.body();
                let text =
                    body.deserialize::<(u32, String)>().map(|(number, text)| (number, Detail::Text(text)));
                let Ok((number, detail)) = text.or_else(|_| {
                    body.deserialize::<(u32, u32)>().map(|(number, reason)| (number, Detail::Number(reason)))
                }) else {
                    continue;
                };
                if let Some(reaction) = lock(&all).signal(name, number, detail) {
                    tell(reaction);
                }
            }
        });
        let mut desktop = Self { service, shown, has_sound: None, report };
        // There may be no service for notifications yet.
        let _ = desktop.abilities();
        Ok(desktop)
    }

    fn abilities(&mut self) -> Result<Vec<String>> {
        let abilities: Vec<String> = self.service.call("GetCapabilities", &())?;
        let has_sound = abilities.iter().any(|ability| ability == "sound");
        if self.has_sound != Some(has_sound) {
            self.has_sound = Some(has_sound);
            (self.report)(Reaction::HasSound(has_sound));
        }
        Ok(abilities)
    }

    fn work(&mut self, job: Job) -> Result<()> {
        match job {
            Job::Show(notification, icon) => self.show(*notification, icon),
            Job::Remove(id) => {
                let number = {
                    let mut shown = lock(&self.shown);
                    shown.find(id).inspect(|number| drop(shown.0.remove(number)))
                };
                number.map_or(Ok(()), |number| self.close(number))
            }
            Job::RemoveAll => {
                let all = std::mem::take(&mut *lock(&self.shown));
                all.0.into_keys().try_for_each(|number| self.close(number))
            }
        }
    }

    fn close(&self, number: u32) -> Result<()> {
        // It fails if the desktop has closed it in the meantime.
        let _ = self.service.call_method("CloseNotification", &number);
        Ok(())
    }

    fn show(&mut self, notification: Notification, icon: Option<PathBuf>) -> Result<()> {
        let abilities = self.abilities()?;
        let can = |ability: &str| abilities.iter().any(|a| a == ability);
        let actions = if can("actions") { actions(&notification, can(REPLY)) } else { Vec::new() };
        let text = if can("body-markup") { escape(&notification.text) } else { notification.text };

        let urgency = notification.urgency as u8;
        let mut hints = HashMap::from([
            ("urgency", Value::from(urgency)),
            ("desktop-entry", launcher::app_id(&notification.package).into()),
        ]);
        let category = match notification.kind {
            Kind::Other => None,
            Kind::Message => Some("im.received"),
            Kind::Email => Some("email.arrived"),
            Kind::Call => Some("call.incoming"),
        };
        hints.extend(category.map(|category| ("category", category.into())));
        if notification.quiet || !can("sound") {
            // Android plays its own if the desktop can't.
            hints.insert("suppress-sound", true.into());
        } else {
            hints.insert("sound-name", "message-new-instant".into());
        }
        let picture = notification.picture.map(image_data).transpose().unwrap_or_else(|error| {
            eprintln!("apklander: a notification has an unusable picture: {error}");
            None
        });
        // Some desktops would show the app's icon instead of the picture otherwise. They know it from the menu entry.
        let icon = icon.filter(|_| picture.is_none()).map(|icon| icon.to_string_lossy().into_owned());
        hints.extend(picture.map(|picture| ("image-data", picture)));

        // Calls and alarms wait for an answer.
        let timeout = if notification.urgency == Urgency::Critical { 0 } else { -1i32 };
        // Nothing can be clicked before we know its number.
        let mut shown = lock(&self.shown);
        let old = shown.find(notification.id);
        let number: u32 = self.service.call(
            "Notify",
            &(
                &notification.app,
                old.unwrap_or(0),
                icon.unwrap_or_default(),
                &notification.title,
                text,
                actions,
                hints,
                timeout,
            ),
        )?;
        old.map(|old| shown.0.remove(&old));
        let reply_button = notification.buttons.iter().position(|(effect, _)| *effect == Effect::TakesReply);
        let reply_button = reply_button.map_or(0, |index| index as u32 + 1);
        shown.0.insert(number, Shown { id: notification.id, clicked: false, reply_button, token: None });
        Ok(())
    }
}

fn lock(shown: &Mutex<AllShown>) -> MutexGuard<'_, AllShown> {
    shown.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Pairs of a name for us and a label for people.
fn actions(notification: &Notification, can_reply: bool) -> Vec<String> {
    let mut actions = Vec::new();
    if notification.click != Effect::None {
        actions.extend([CLICK.into(), "Open".into()]);
    }
    let mut has_reply = false;
    for (index, (effect, label)) in notification.buttons.iter().enumerate() {
        let name = match effect {
            _ if label.is_empty() => continue,
            Effect::None => continue,
            // Without a place to type, a click on the notification still opens the conversation.
            Effect::TakesReply if !can_reply || has_reply => continue,
            Effect::TakesReply => {
                has_reply = true;
                REPLY.into()
            }
            Effect::OpensScreen | Effect::InBackground => (index + 1).to_string(),
        };
        actions.extend([name, label.clone()]);
    }
    actions
}

/// Many desktops show the text as HTML.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn image_data(picture: Picture) -> Result<Value<'static>> {
    let Picture { width, height, pixels } = picture;
    let pixels = files::read_small(pixels, MAX_PICTURE)?;
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) * 4 != pixels.len() as u64 {
        return Err(format!("{width}x{height} pixels in {} bytes", pixels.len()).into());
    }
    let (width, height) = (width as i32, height as i32);
    Ok(Value::from((width, height, width * 4, true, 8i32, 4i32, pixels)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(click: Effect, buttons: &[(Effect, &str)]) -> Notification {
        Notification {
            id: 7,
            quiet: false,
            kind: Kind::Message,
            urgency: Urgency::Normal,
            click,
            buttons: buttons.iter().map(|&(effect, label)| (effect, label.into())).collect(),
            package: "org.example.chat".into(),
            app: "Chat".into(),
            title: "Ada".into(),
            text: "Hi".into(),
            picture: None,
        }
    }

    fn shown() -> AllShown {
        AllShown(HashMap::from([(31, Shown { id: 7, clicked: false, reply_button: 2, token: None })]))
    }

    #[test]
    fn buttons_keep_their_numbers() {
        let buttons =
            [(Effect::None, "Nothing"), (Effect::TakesReply, "Reply"), (Effect::InBackground, "Read")];
        let notification = notification(Effect::OpensScreen, &buttons);
        assert_eq!(actions(&notification, true), ["default", "Open", "inline-reply", "Reply", "3", "Read"]);
        assert_eq!(actions(&notification, false), ["default", "Open", "3", "Read"]);
        assert!(actions(&self::notification(Effect::None, &[]), true).is_empty());
    }

    #[test]
    fn a_click_brings_its_token() {
        let mut all = shown();
        assert_eq!(all.signal("ActivationToken", 31, Detail::Text("abc".into())), None);
        let clicked = all.signal("ActionInvoked", 31, Detail::Text("default".into()));
        let expected =
            Reaction::Clicked { id: 7, button: 0, reply: String::new(), token: Some("abc".into()) };
        assert_eq!(clicked, Some(expected));
        // It can still be removed when Android does the same.
        assert_eq!(all.find(7), Some(31));
        assert_eq!(all.signal("NotificationClosed", 31, Detail::Number(2)), None);
    }

    #[test]
    fn only_people_dismiss() {
        assert_eq!(shown().signal("NotificationClosed", 31, Detail::Number(1)), None);
        let dismissed = shown().signal("NotificationClosed", 31, Detail::Number(2));
        assert_eq!(dismissed, Some(Reaction::Dismissed { id: 7 }));
        // Those of other programs.
        assert_eq!(shown().signal("NotificationClosed", 32, Detail::Number(2)), None);
        assert_eq!(shown().signal("ActionInvoked", 32, Detail::Text("default".into())), None);
    }

    #[test]
    fn replies_belong_to_their_button() {
        let reply = shown().signal("NotificationReplied", 31, Detail::Text("Hello".into()));
        let expected = Reaction::Clicked { id: 7, button: 2, reply: "Hello".into(), token: None };
        assert_eq!(reply, Some(expected));
    }

    #[test]
    fn pictures_need_the_right_size() {
        let picture = |width, bytes: usize| Picture {
            width,
            height: 2,
            pixels: files::in_memory(&vec![0; bytes]).unwrap(),
        };
        assert!(image_data(picture(2, 16)).is_ok());
        assert!(image_data(picture(2, 15)).is_err());
        assert!(image_data(picture(0, 0)).is_err());
        assert!(image_data(picture(u32::MAX, 16)).is_err());
    }
}
