//! Time's KTalk plugin endpoints.

use reqwest::{Method, header};
use serde::Deserialize;
use serde_json::json;

use crate::{ApiError, Client, Result};

#[derive(Deserialize)]
struct WebAppPlugin {
    id: String,
}

#[derive(Deserialize)]
struct MeetingCreated {
    meeting_id: String,
}

impl Client {
    /// Whether the server advertises an active KTalk web app plugin.
    pub async fn ktalk_available(&self) -> Result<bool> {
        let plugins: Vec<WebAppPlugin> = self.get_list("plugins/webapp").await?;
        Ok(plugins.iter().any(|plugin| plugin.id == "ktalk"))
    }

    /// Creates a KTalk meeting. Time's plugin publishes the meeting card
    /// to the channel, which arrives through the regular post stream.
    pub async fn start_ktalk_meeting(&self, channel_id: &str) -> Result<()> {
        let url = self.plugin_url("ktalk/api/v1/meetings")?;
        let body = json!({
            "channel_id": channel_id,
            "personal": false,
            "topic": "",
            "meeting_id": "",
        });
        let response: MeetingCreated = self
            .json_at(
                Method::POST,
                url,
                &[],
                Some(&body),
                &[(
                    header::ORIGIN,
                    self.base_url().origin().ascii_serialization(),
                )],
            )
            .await?;
        if response.meeting_id.is_empty() {
            return Err(ApiError::Decode("KTalk did not return a meeting ID".into()));
        }
        Ok(())
    }
}
