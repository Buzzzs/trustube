pub mod yt;

pub use yt::{MediaItem, SearchMode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueState {
    pub now_playing: Option<MediaItem>,
    pub user_queue: Vec<MediaItem>,
    pub auto_queue: Vec<MediaItem>,
    pub autoplay_enabled: bool,
}

impl Default for QueueState {
    fn default() -> Self {
        Self {
            now_playing: None,
            user_queue: Vec::new(),
            auto_queue: Vec::new(),
            autoplay_enabled: true,
        }
    }
}

impl QueueState {
    pub fn start_playback(&mut self, item: MediaItem, force_refresh_auto: bool) {
        self.now_playing = Some(item);
        if force_refresh_auto {
            self.auto_queue.clear();
        }
    }
}
