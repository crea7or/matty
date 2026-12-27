//! Which links join a meeting (#1706): Zoom, Google Meet, Teams, Webex and
//! Jitsi ones get a "Join" button on the desktop and on phones. Links are
//! matched by host and path shape, so an ordinary link to one of these sites
//! gets no button.

/// A Time server's KTalk meeting card. The browser URL can contain a room
/// credential, so the debug view does not print it.
#[derive(Clone, PartialEq, Eq)]
pub struct KTalkMeeting {
    topic: String,
    room: url::Url,
    ticket: Option<String>,
    expires_at: Option<i64>,
}

impl std::fmt::Debug for KTalkMeeting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KTalkMeeting").finish_non_exhaustive()
    }
}

impl KTalkMeeting {
    /// Reads a dedicated KTalk post. Only a KTalk HTTPS destination may
    /// receive a credential embedded in the card.
    pub fn from_post(post: &matty_api::models::Post) -> Option<Self> {
        if post.kind != "custom_ktalk" {
            return None;
        }
        let field = |name: &str| post.props.get(name).and_then(serde_json::Value::as_str);
        let room = url::Url::parse(field("meeting_link")?).ok()?;
        let host = room.host_str()?;
        if room.scheme() != "https"
            || !(host == "ktalk.ru" || host.ends_with(".ktalk.ru"))
            || room.port().is_some()
            || !room.username().is_empty()
            || room.password().is_some()
            || room.path().trim_matches('/').is_empty()
        {
            return None;
        }
        let ticket = (post
            .props
            .get("jwt_meeting")
            .and_then(serde_json::Value::as_bool)
            == Some(true))
        .then(|| {
            field("meeting_jwt")
                .filter(|ticket| !ticket.is_empty())
                .map(str::to_owned)
        })
        .flatten();
        let expires_at = post
            .props
            .get("jwt_meeting_valid_until")
            .and_then(serde_json::Value::as_i64)
            .filter(|time| *time > 0);
        let topic = field("meeting_topic")
            .filter(|topic| !topic.trim().is_empty())
            .or_else(|| field("default_meeting_topic"))
            .unwrap_or_default()
            .to_owned();
        Some(Self {
            topic,
            room,
            ticket,
            expires_at,
        })
    }

    /// The meeting name supplied by the plugin.
    pub fn topic(&self) -> &str {
        &self.topic
    }

    /// Joins in the browser using the card's unexpired KTalk ticket, when
    /// present. An expired ticket leaves authentication to the browser.
    pub fn browser_url(&self, now_unix_seconds: i64) -> url::Url {
        let mut url = self.room.clone();
        if let Some(ticket) = self.ticket.as_deref()
            && self
                .expires_at
                .is_none_or(|expiry| now_unix_seconds < expiry)
            && !url.query_pairs().any(|(key, _)| key == "jwt")
        {
            url.query_pairs_mut().append_pair("jwt", ticket);
        }
        if url.fragment().is_none()
            && !self.topic.is_empty()
            && let Ok(name) = serde_json::to_string(&self.topic)
        {
            let mut fragment = url::form_urlencoded::Serializer::new(String::new());
            fragment.append_pair("config.callDisplayName", &name);
            url.set_fragment(Some(&fragment.finish().replace('+', "%20")));
        }
        url
    }
}

/// A meeting service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    /// Zoom.
    Zoom,
    /// Google Meet.
    Meet,
    /// Microsoft Teams.
    Teams,
    /// Webex.
    Webex,
    /// Jitsi Meet.
    Jitsi,
}

impl Provider {
    /// The service's own name, which is never translated.
    pub fn name(self) -> &'static str {
        match self {
            Provider::Zoom => "Zoom",
            Provider::Meet => "Google Meet",
            Provider::Teams => "Teams",
            Provider::Webex => "Webex",
            Provider::Jitsi => "Jitsi",
        }
    }
}

/// The meeting `url` joins, if it is one.
pub fn provider(url: &str) -> Option<Provider> {
    let parsed = url::Url::parse(url).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    let host = parsed.host_str()?.to_lowercase();
    let path = parsed.path();
    let under = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    if under("zoom.us") || under("zoom.com") {
        return ["/j/", "/my/", "/w/", "/wc/join/"]
            .iter()
            .any(|start| path.starts_with(start) && path.len() > start.len())
            .then_some(Provider::Zoom);
    }
    if host == "meet.google.com" {
        // Meeting codes look like abc-defg-hij.
        let code = path.trim_start_matches('/');
        let parts: Vec<&str> = code.split('-').collect();
        let shaped = parts.len() == 3
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_lowercase()));
        return shaped.then_some(Provider::Meet);
    }
    if host == "teams.microsoft.com" || host == "teams.live.com" {
        return (path.starts_with("/l/meetup-join/") || path.starts_with("/meet/"))
            .then_some(Provider::Teams);
    }
    if under("webex.com") {
        return (path.contains("/meet/") || path.contains("/j.php") || path.contains("/join/"))
            .then_some(Provider::Webex);
    }
    if host == "meet.jit.si" {
        let room = path.trim_matches('/');
        return (!room.is_empty() && !room.contains('/')).then_some(Provider::Jitsi);
    }
    None
}

fn might_have_meeting_link(body: &str) -> bool {
    let contains_ascii_ci = |needle: &[u8]| {
        body.as_bytes()
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle))
    };
    contains_ascii_ci(b"https://")
        && (contains_ascii_ci(b"zoom.")
            || contains_ascii_ci(b"meet.google.")
            || contains_ascii_ci(b"teams.")
            || contains_ascii_ci(b"webex.")
            || contains_ascii_ci(b"meet.jit.si"))
}

/// The first meeting link in a message's text, with what it joins.
pub fn in_message(body: &str) -> Option<(Provider, String)> {
    if !might_have_meeting_link(body) {
        return None;
    }
    let document = matty_markdown::parse(body);
    matty_markdown::web_links(&document)
        .into_iter()
        .find_map(|url| Some((provider(&url)?, url)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meeting_links_are_known_by_host_and_path() {
        assert_eq!(
            provider("https://us02web.zoom.us/j/8123456789?pwd=x"),
            Some(Provider::Zoom)
        );
        assert_eq!(provider("https://zoom.us/pricing"), None);
        assert_eq!(
            provider("https://meet.google.com/abc-defg-hij"),
            Some(Provider::Meet)
        );
        assert_eq!(provider("https://meet.google.com/landing"), None);
        assert_eq!(
            provider("https://teams.microsoft.com/l/meetup-join/19%3ameeting_x/0"),
            Some(Provider::Teams)
        );
        assert_eq!(provider("https://teams.microsoft.com/l/channel/x"), None);
        assert_eq!(
            provider("https://acme.webex.com/meet/ada"),
            Some(Provider::Webex)
        );
        assert_eq!(
            provider("https://meet.jit.si/TeamStandup"),
            Some(Provider::Jitsi)
        );
        assert_eq!(provider("https://meet.jit.si/"), None);
        assert_eq!(provider("http://zoom.us/j/123"), None);
        assert_eq!(provider("https://notzoom.us/j/123"), None);
    }

    #[test]
    fn the_first_meeting_link_in_a_message_is_found() {
        let (found, url) = in_message(
            "Notes at https://example.com/doc, call at https://meet.google.com/abc-defg-hij",
        )
        .expect("a meeting");
        assert_eq!(found, Provider::Meet);
        assert_eq!(url, "https://meet.google.com/abc-defg-hij");
        assert!(in_message("`https://meet.jit.si/Code` in code").is_none());
    }
}
