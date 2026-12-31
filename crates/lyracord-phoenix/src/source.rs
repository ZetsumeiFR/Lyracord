//! Requests to Discord's update hosts, and to nothing else.

use std::time::Duration;

use ureq::Agent;
use ureq::Body;
use ureq::config::AutoHeaderValue;
use ureq::http::Response;
use ureq::http::header::LOCATION;
use url::{Host, Url};

use crate::{Error, Platform};

const MANIFESTS: &str = "https://updates.discord.com/distributions/phoenix/manifests/latest";
const DOMAINS: [&str; 2] = ["discord.com", "discordapp.net"];
const MAX_REDIRECTS: usize = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Limits each silence, not the whole download, which may take an hour on a slow line.
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub(crate) struct Source {
    agent: Agent,
    allowed: AllowedHosts,
    manifests: Url,
}

impl Source {
    pub fn official() -> Self {
        let manifests = Url::parse(MANIFESTS).expect("the constant is a URL");
        Self::new(AllowedHosts::default(), manifests, IDLE_TIMEOUT)
    }

    /// Only this crate's own tests can reach another server than Discord's.
    #[cfg(test)]
    pub fn for_test_server(server: &crate::test_support::TestServer, idle: Duration) -> Self {
        let allowed = AllowedHosts {
            test_server: Some(server.address),
        };
        Self::new(allowed, server.url("/manifest"), idle)
    }

    fn new(allowed: AllowedHosts, manifests: Url, idle: Duration) -> Self {
        let agent = Agent::config_builder()
            // A proxy from the environment would be one more host.
            .proxy(None)
            // `get` follows redirects itself, to check each address.
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent(AutoHeaderValue::None)
            .timeout_resolve(Some(CONNECT_TIMEOUT))
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_recv_response(Some(idle))
            .timeout_per_read(Some(idle))
            .timeout_per_write(Some(idle))
            .build()
            .new_agent();
        Self {
            agent,
            allowed,
            manifests,
        }
    }

    /// Where the newest stable build for `platform` is described.
    pub fn manifest_url(&self, platform: Platform) -> Url {
        let mut url = self.manifests.clone();
        url.query_pairs_mut()
            .extend_pairs(platform.query())
            .append_pair("channel", "stable");
        url
    }

    /// Requests `url` and follows redirects within the allowed hosts.
    pub fn get(&self, url: &Url) -> Result<Response<Body>, Error> {
        let mut url = self.allowed.check(url.clone())?;
        for _ in 0..=MAX_REDIRECTS {
            let response =
                self.agent
                    .get(url.as_str())
                    .call()
                    .map_err(|source| Error::Request {
                        url: url.clone(),
                        source: Box::new(source),
                    })?;
            match response.status().as_u16() {
                200 => return Ok(response),
                301 | 302 | 303 | 307 | 308 => {}
                status => return Err(Error::Status { url, status }),
            }
            let target = response
                .headers()
                .get(LOCATION)
                .and_then(|location| url.join(location.to_str().ok()?).ok());
            let Some(target) = target else {
                return Err(Error::BadRedirect { url });
            };
            url = self.allowed.check(target)?;
        }
        Err(Error::TooManyRedirects(url))
    }
}

#[derive(Debug, Default)]
struct AllowedHosts {
    #[cfg(test)]
    test_server: Option<std::net::SocketAddr>,
}

impl AllowedHosts {
    fn check(&self, url: Url) -> Result<Url, Error> {
        #[cfg(test)]
        if let Some(address) = self.test_server
            && url.scheme() == "http"
            && url.host() == Some(Host::Ipv4(std::net::Ipv4Addr::LOCALHOST))
            && url.port() == Some(address.port())
        {
            return Ok(url);
        }
        let official = match url.host() {
            Some(Host::Domain(host)) if host.split('.').any(str::is_empty) => false,
            Some(Host::Domain(host)) => DOMAINS.iter().any(|domain| {
                host.strip_suffix(domain)
                    .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
            }),
            Some(Host::Ipv4(_) | Host::Ipv6(_)) | None => false,
        };
        let plain = url.port().is_none() && url.username().is_empty() && url.password().is_none();
        if official && plain && url.scheme() == "https" {
            Ok(url)
        } else {
            Err(Error::AddressNotAllowed(url))
        }
    }
}

#[cfg(test)]
mod tests;
