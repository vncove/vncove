//! Checks for web addresses that come from saved links or downloaded pages.

use std::net::{IpAddr, Ipv4Addr};

use reqwest::Url;

/// Largest page or API answer VNCove reads into memory.
pub const MAX_PAGE_BYTES: usize = 8 * 1024 * 1024;
/// Largest cover image VNCove downloads.
pub const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;

/// Parse an `http(s)` address that is not on this computer or the local network.
/// Host names are not resolved, so a public name that points at a private address passes.
pub fn public_url(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw.trim()).map_err(|_| "That link is not a valid web address.".to_string())?;
    check_public(&url)?;
    Ok(url)
}

/// Parse a link to itch.io or one of its creator subdomains, upgraded to HTTPS.
pub fn itch_url(raw: &str) -> Result<Url, String> {
    let mut url = public_url(raw)?;
    let host = url.host_str().unwrap_or_default();
    if host != "itch.io" && !host.ends_with(".itch.io") {
        return Err("URL is not an itch.io link".into());
    }
    if url.scheme() == "http" {
        let _ = url.set_scheme("https");
    }
    Ok(url)
}

/// Follow redirects only to addresses that [`public_url`] would accept.
pub fn redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        match check_public(attempt.url()) {
            Ok(()) => attempt.follow(),
            Err(e) => attempt.error(e),
        }
    })
}

/// Read a response body, giving up once it passes `max` bytes.
pub async fn read_limited(mut resp: reqwest::Response, max: usize) -> Result<Vec<u8>, String> {
    let too_large = || format!("The response was larger than {} MB.", max / (1024 * 1024));
    if resp.content_length().is_some_and(|len| len > max as u64) {
        return Err(too_large());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        if body.len() + chunk.len() > max {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub async fn read_page(resp: reqwest::Response) -> Result<String, String> {
    let body = read_limited(resp, MAX_PAGE_BYTES).await?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

pub async fn read_json(resp: reqwest::Response) -> Result<serde_json::Value, String> {
    let body = read_limited(resp, MAX_PAGE_BYTES).await?;
    serde_json::from_slice(&body).map_err(|e| e.to_string())
}

fn check_public(url: &Url) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Only http and https links are supported.".into());
    }
    let host = url.host_str().unwrap_or_default().trim_end_matches('.');
    if host.is_empty() || is_local_host(host) {
        return Err("Links to this computer or the local network are not supported.".into());
    }
    Ok(())
}

fn is_local_host(host: &str) -> bool {
    match host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => is_local_v4(ip),
        Ok(IpAddr::V6(ip)) => match ip.to_ipv4_mapped() {
            Some(v4) => is_local_v4(v4),
            None => {
                let first = ip.segments()[0];
                ip.is_loopback()
                    || ip.is_unspecified()
                    || (first & 0xfe00) == 0xfc00 // unique local
                    || (first & 0xffc0) == 0xfe80 // link local
            }
        },
        Err(_) => host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local"),
    }
}

fn is_local_v4(ip: Ipv4Addr) -> bool {
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.octets()[0] == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn only_real_itch_hosts_are_itch_links() {
        for url in [
            "https://evil.example/?itch.io",
            "https://itch.io.evil.example/game",
            "https://notitch.io/game",
            "https://user@evil.example/itch.io",
            "file:///itch.io",
        ] {
            assert!(itch_url(url).is_err(), "{url}");
        }
        assert_eq!(itch_url(" http://dev.itch.io/game ").unwrap().as_str(), "https://dev.itch.io/game");
        assert!(itch_url("https://itch.io/embed/1").is_ok());
    }

    #[test]
    fn local_addresses_and_other_schemes_are_not_public() {
        for url in [
            "http://localhost:8080/",
            "http://localhost./",
            "http://nas.local/",
            "http://127.0.0.1/",
            "http://2130706433/", // 127.0.0.1 as one number
            "http://192.168.1.1/",
            "http://169.254.169.254/",
            "http://0.0.0.0/",
            "http://[::1]/",
            "http://[::ffff:10.0.0.1]/",
            "http://[fd00::1]/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "not a url",
        ] {
            assert!(public_url(url).is_err(), "{url}");
        }
        assert!(public_url("https://example.com/game").is_ok());
        assert!(public_url("http://93.184.216.34/").is_ok());
    }

    /// Answer one request on loopback with `response`.
    fn serve(response: String) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0u8; 2048]);
            let _ = stream.write_all(response.as_bytes());
        });
        url
    }

    #[tokio::test]
    async fn bodies_over_the_limit_are_refused_without_a_declared_length() {
        let url = serve(format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{}", "x".repeat(5000)));
        let resp = reqwest::get(&url).await.unwrap();
        assert!(read_limited(resp, 1000).await.is_err());

        let url = serve("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nhello".into());
        let resp = reqwest::get(&url).await.unwrap();
        assert_eq!(read_limited(resp, 1000).await.unwrap(), b"hello");
    }

    #[tokio::test]
    async fn redirects_to_local_addresses_are_refused() {
        let target = serve("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".into());
        let url = serve(format!("HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\n\r\n"));
        let client = reqwest::Client::builder().redirect(redirect_policy()).build().unwrap();
        assert!(client.get(&url).send().await.is_err());
    }
}
