use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignalMessage {
    pub kind: String, // "viewer_ready", "answer", "ice", "stop_stream"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
}

#[derive(Debug, Clone)]
pub struct EphemeralFrame {
    pub bytes: Vec<u8>,
    pub content_type: String,
    pub seq: u64,
}

#[derive(Clone, Default)]
pub struct MediaSignalHub {
    participant_channels: Arc<Mutex<HashMap<String, broadcast::Sender<SignalMessage>>>>,
    ephemeral_frames: Arc<Mutex<HashMap<String, EphemeralFrame>>>,
}

impl MediaSignalHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// Subscribes a participant's signaling SSE stream for a specific session_id.
    pub fn subscribe_participant(&self, session_id: &str) -> broadcast::Receiver<SignalMessage> {
        let mut map = self
            .participant_channels
            .lock()
            .expect("signaling hub mutex poisoned");
        let tx = map
            .entry(session_id.to_string())
            .or_insert_with(|| broadcast::channel(32).0);
        tx.subscribe()
    }

    /// Sends a signaling message (viewer_ready, WebRTC answer/ICE, or stop_stream) to the participant.
    pub fn send_to_participant(&self, session_id: &str, msg: SignalMessage) {
        let map = self
            .participant_channels
            .lock()
            .expect("signaling hub mutex poisoned");
        if let Some(tx) = map.get(session_id) {
            let _ = tx.send(msg);
        }
    }

    /// Stores the latest transient preview frame strictly in memory (never written to disk or SQLite).
    pub fn set_ephemeral_frame(
        &self,
        session_id: &str,
        bytes: Vec<u8>,
        content_type: String,
    ) -> u64 {
        let mut map = self
            .ephemeral_frames
            .lock()
            .expect("ephemeral frame mutex poisoned");
        let next_seq = map.get(session_id).map(|f| f.seq + 1).unwrap_or(1);
        map.insert(
            session_id.to_string(),
            EphemeralFrame {
                bytes,
                content_type,
                seq: next_seq,
            },
        );
        next_seq
    }

    /// Reads the latest transient preview frame from memory.
    pub fn get_ephemeral_frame(&self, session_id: &str) -> Option<EphemeralFrame> {
        let map = self
            .ephemeral_frames
            .lock()
            .expect("ephemeral frame mutex poisoned");
        map.get(session_id).cloned()
    }

    /// Immediately clears ephemeral frames and signaling state for a session when stopped or disconnected.
    pub fn clear_session(&self, session_id: &str) {
        {
            let mut frames = self
                .ephemeral_frames
                .lock()
                .expect("ephemeral frame mutex poisoned");
            frames.remove(session_id);
        }
        {
            let mut channels = self
                .participant_channels
                .lock()
                .expect("signaling hub mutex poisoned");
            if let Some(tx) = channels.get(session_id) {
                let _ = tx.send(SignalMessage {
                    kind: "stop_stream".to_string(),
                    payload: None,
                });
            }
            channels.remove(session_id);
        }
    }
}
