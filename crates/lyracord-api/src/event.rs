use crate::{Permission, SiteId};

/// What a plugin decides about an event. `T` is what it may put in place; it is
/// [`Infallible`](std::convert::Infallible) for events that can only pass or be blocked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict<T> {
    /// Leave the event as it is.
    Pass,
    /// Go on with this value instead.
    Replace(T),
    /// Stop the event. No later plugin sees it.
    Block,
}

/// Discord's number for a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChannelId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    New,
    Edit,
}

/// The user sends a message or saves an edit. A replacement is the new text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageSend {
    pub channel: ChannelId,
    pub kind: MessageKind,
    pub text: String,
}

impl MessageSend {
    pub const SITE: SiteId = SiteId::MessageSend;

    /// What a plugin needs to receive this event.
    pub const fn permission(&self) -> Permission {
        match self.kind {
            MessageKind::New => Permission::MessageSend,
            MessageKind::Edit => Permission::MessageEdit,
        }
    }
}

/// The user uploads a file. A replacement is the new name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadName {
    pub name: String,
}

impl UploadName {
    pub const SITE: SiteId = SiteId::UploadName;
    pub const PERMISSION: Permission = Permission::UploadName;
}

/// Discord is about to tell a channel that the user is typing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Typing {
    pub channel: ChannelId,
}

impl Typing {
    pub const SITE: SiteId = SiteId::Typing;
    pub const PERMISSION: Permission = Permission::Typing;
}

/// Discord is about to send a report about the user or the client. The content stays out of
/// the contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Telemetry {
    Usage,
    Crash,
}

impl Telemetry {
    pub const SITE: SiteId = SiteId::Telemetry;
    pub const PERMISSION: Permission = Permission::Telemetry;
}
