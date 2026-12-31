use std::time::Duration;

use super::*;
use crate::test_support::{Fault, Reply, TestServer};

fn allowed(url: &str) -> bool {
    AllowedHosts::default()
        .check(Url::parse(url).unwrap())
        .is_ok()
}

fn source_for(server: &TestServer) -> Source {
    Source::for_test_server(server, Duration::from_secs(10))
}

#[test]
fn official_hosts_are_allowed() {
    for url in [
        "https://discord.com/api",
        "https://updates.discord.com/distributions",
        "https://stable.dl2.discordapp.net/distro",
        "https://DISCORDAPP.net:443/",
    ] {
        assert!(allowed(url), "{url}");
    }
}

#[test]
fn every_other_address_is_refused() {
    for url in [
        "http://discord.com/",
        "ftp://discord.com/",
        "https://discord.com.example.org/",
        "https://evildiscord.com/",
        "https://discordapp.net.example.org/",
        "https://discord.com@example.org/",
        "https://user:password@discord.com/",
        "https://discord.com:8443/",
        "https://discord.com./",
        "https://.discord.com/",
        "https://a..discord.com/",
        "https://d\u{456}scord.com/",
        "https://discordapp.com/",
        "https://discord.co/",
        "https://127.0.0.1/",
        "http://127.0.0.1:8080/",
    ] {
        assert!(!allowed(url), "{url}");
    }
}

#[test]
fn a_redirect_within_the_allowed_hosts_is_followed() {
    let server = TestServer::start();
    server.serve("/a", Reply::redirect("/b"));
    server.serve("/b", Reply::ok("here"));

    let mut response = source_for(&server).get(&server.url("/a")).unwrap();

    assert_eq!(response.body_mut().read_to_string().unwrap(), "here");
}

#[test]
fn a_redirect_to_a_foreign_host_is_refused_before_contact() {
    let server = TestServer::start();
    let foreign = TestServer::start();
    foreign.serve("/b", Reply::ok("stolen"));
    server.serve("/a", Reply::redirect(foreign.url("/b")));

    let error = source_for(&server).get(&server.url("/a")).unwrap_err();

    assert!(matches!(error, Error::AddressNotAllowed(url) if url == foreign.url("/b")));
    assert!(foreign.requests().is_empty());
}

#[test]
fn a_second_redirect_is_checked_like_the_first() {
    let server = TestServer::start();
    server.serve("/a", Reply::redirect("/b"));
    server.serve("/b", Reply::redirect("https://discord.com.example.org/c"));

    let error = source_for(&server).get(&server.url("/a")).unwrap_err();

    assert!(matches!(error, Error::AddressNotAllowed(_)), "{error:?}");
}

#[test]
fn a_redirect_to_plain_http_is_refused() {
    let server = TestServer::start();
    server.serve("/a", Reply::redirect("http://discord.com/b"));

    let error = source_for(&server).get(&server.url("/a")).unwrap_err();

    assert!(matches!(error, Error::AddressNotAllowed(_)), "{error:?}");
}

#[test]
fn a_redirect_loop_ends() {
    let server = TestServer::start();
    server.serve("/a", Reply::redirect("/a"));

    let error = source_for(&server).get(&server.url("/a")).unwrap_err();

    assert!(matches!(error, Error::TooManyRedirects(_)), "{error:?}");
}

#[test]
fn a_request_carries_only_neutral_headers() {
    let server = TestServer::start();
    server.serve("/a", Reply::ok(""));

    source_for(&server).get(&server.url("/a")).unwrap();

    let requests = server.requests();
    let mut names: Vec<_> = requests[0]
        .lines()
        .skip(1)
        .filter_map(|line| Some(line.split_once(':')?.0.to_ascii_lowercase()))
        .collect();
    names.sort();
    assert_eq!(names, ["accept", "host"]);
}

#[test]
fn a_silent_server_ends_the_download_at_the_idle_timeout() {
    let server = TestServer::start();
    let mut reply = Reply::ok("never complete");
    reply.fault = Some(Fault::Stall { after: 5 });
    server.serve("/a", reply);
    let source = Source::for_test_server(&server, Duration::from_millis(100));

    let mut response = source.get(&server.url("/a")).unwrap();

    assert!(response.body_mut().read_to_vec().is_err());
}
