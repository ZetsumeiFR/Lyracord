use lyracord_api::SiteId;

use crate::HostSite;

pub(super) static SITE: HostSite = HostSite::inactive(SiteId::MessageSend);
