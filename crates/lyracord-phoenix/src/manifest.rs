//! Discord's answer to "what is the newest build".

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, de};
use url::Url;

/// More than any real package, which had 340 MB at the end of 2026.
const MAX_PACKAGE_SIZE: u64 = 2 << 30;

/// The systems Lyracord supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    LinuxX64,
    MacosArm64,
}

impl Platform {
    /// The platform and architecture in Discord's words.
    pub(crate) fn query(self) -> [(&'static str, &'static str); 2] {
        match self {
            Self::LinuxX64 => [("platform", "linux"), ("arch", "x64")],
            Self::MacosArm64 => [("platform", "osx"), ("arch", "arm64")],
        }
    }

    pub(crate) fn folder(self) -> &'static str {
        match self {
            Self::LinuxX64 => "linux-x64",
            Self::MacosArm64 => "osx-arm64",
        }
    }

    /// The client itself, below a build's folder.
    pub(crate) fn main_binary(self) -> &'static str {
        match self {
            Self::LinuxX64 => "files/bin/discord-phoenix",
            Self::MacosArm64 => "files/Discord.app/Contents/MacOS/Discord",
        }
    }
}

/// A Phoenix version, such as `2.0.102204`. Newer versions compare greater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Version([u32; 3]);

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, build] = self.0;
        write!(formatter, "{major}.{minor}.{build}")
    }
}

/// The text is not a version in the form `2.0.102204`.
#[derive(Debug, thiserror::Error)]
#[error("not a Phoenix version")]
pub struct InvalidVersion;

impl FromStr for Version {
    type Err = InvalidVersion;

    fn from_str(text: &str) -> Result<Self, InvalidVersion> {
        let parts: Result<Vec<u32>, _> = text.split('.').map(str::parse).collect();
        let parts = parts.map_err(|_| InvalidVersion)?;
        let version = Self(parts.try_into().map_err(|_| InvalidVersion)?);
        // One spelling per version, because the text is also a folder name.
        if version.to_string() == text {
            Ok(version)
        } else {
            Err(InvalidVersion)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sha256([u8; 32]);

impl From<[u8; 32]> for Sha256 {
    fn from(digest: [u8; 32]) -> Self {
        Self(digest)
    }
}

impl TryFrom<String> for Sha256 {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let digit = |byte: u8| match byte {
            b'0'..=b'9' => Ok(byte - b'0'),
            b'a'..=b'f' => Ok(byte - b'a' + 10),
            _ => Err("a SHA-256 is written in lowercase hexadecimal"),
        };
        let (pairs, rest) = text.as_bytes().as_chunks::<2>();
        if pairs.len() != 32 || !rest.is_empty() {
            return Err("a SHA-256 has 64 digits");
        }
        let mut digest = [0; 32];
        for (byte, [high, low]) in digest.iter_mut().zip(pairs) {
            *byte = digit(*high)? << 4 | digit(*low)?;
        }
        Ok(Self(digest))
    }
}

impl From<Sha256> for String {
    fn from(digest: Sha256) -> Self {
        digest.to_string()
    }
}

impl fmt::Display for Sha256 {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|byte| write!(formatter, "{byte:02x}"))
    }
}

impl fmt::Debug for Sha256 {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct Manifest {
    pub full: Package,
}

/// A complete build, as opposed to the difference from an older one.
#[derive(Debug, Deserialize)]
pub(crate) struct Package {
    #[serde(rename = "host_version")]
    pub version: Version,
    #[serde(rename = "package_sha256")]
    pub sha256: Sha256,
    #[serde(rename = "package_size", deserialize_with = "package_size")]
    pub size: u64,
    pub url: Url,
}

fn package_size<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    let size = u64::deserialize(deserializer)?;
    if (1..=MAX_PACKAGE_SIZE).contains(&size) {
        Ok(size)
    } else {
        Err(de::Error::custom(format_args!(
            "a package of {size} bytes is not plausible"
        )))
    }
}
