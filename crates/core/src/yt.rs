use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchMode {
    Music,
    Video,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaItem {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub duration: String,
    pub is_music: bool,
    pub thumbnail_url: Option<String>,
}

/// Pencarian lewat YouTube InnerTube API.
/// Mode Music otomatis memfilter ke kategori Songs di YouTube Music.
pub async fn search(query: &str, mode: SearchMode) -> Result<Vec<MediaItem>> {
    let client = reqwest::Client::new();
    let (url, body) = match mode {
        SearchMode::Music => (
            "https://music.youtube.com/youtubei/v1/search",
            json!({
                "context": {
                    "client": {
                        "clientName": "WEB_REMIX",
                        "clientVersion": "1.20240101.01.00",
                        "hl": "en",
                        "gl": "US"
                    }
                },
                "query": query,
                "params": "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D" // Filter khusus Songs
            }),
        ),
        SearchMode::Video => (
            "https://www.youtube.com/youtubei/v1/search",
            json!({
                "context": {
                    "client": {
                        "clientName": "WEB",
                        "clientVersion": "2.20240101.00.00",
                        "hl": "en",
                        "gl": "US"
                    }
                },
                "query": query
            }),
        ),
    };

    let resp = client
        .post(url)
        .header("User-Agent", "Mozilla/5.0")
        .json(&body)
        .send()
        .await?
        .json::<serde_json::Value>()
        .await?;

    let mut results = Vec::new();
    match mode {
        SearchMode::Music => parse_music_results(&resp, &mut results),
        SearchMode::Video => parse_video_results(&resp, &mut results),
    }

    if results.is_empty() {
        return Err(anyhow!("Tidak ada hasil untuk \"{query}\""));
    }
    Ok(results)
}

fn parse_music_results(v: &serde_json::Value, out: &mut Vec<MediaItem>) {
    if let Some(tabs) = v.pointer("/contents/tabbedSearchResultsRenderer/tabs").and_then(|t| t.as_array()) {
        for tab in tabs {
            if let Some(sections) = tab
                .pointer("/tabRenderer/content/sectionListRenderer/contents")
                .and_then(|s| s.as_array())
            {
                for sec in sections {
                    if let Some(items) = sec
                        .pointer("/musicShelfRenderer/contents")
                        .and_then(|i| i.as_array())
                    {
                        for item in items {
                            let Some(m) = item.pointer("/musicResponsiveListItemRenderer") else {
                                continue;
                            };
                            let Some(vid) = m
                                .pointer("/playlistItemData/videoId")
                                .and_then(|x| x.as_str())
                            else {
                                continue;
                            };
                            let title = m
                                .pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/text")
                                .and_then(|x| x.as_str())
                                .unwrap_or("Unknown")
                                .to_string();
                            let artist = m
                                .pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text/runs/0/text")
                                .and_then(|x| x.as_str())
                                .unwrap_or("Unknown Artist")
                                .to_string();
                            let duration = m
                                .pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text/runs")
                                .and_then(|r| r.as_array())
                                .and_then(|arr| arr.last())
                                .and_then(|last| last.get("text"))
                                .and_then(|x| x.as_str())
                                .unwrap_or("0:00")
                                .to_string();
                            let thumb = m
                                .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails/0/url")
                                .and_then(|x| x.as_str())
                                .map(|s| s.to_string());

                            out.push(MediaItem {
                                video_id: vid.to_string(),
                                title,
                                artist,
                                duration,
                                is_music: true,
                                thumbnail_url: thumb,
                            });
                        }
                    }
                }
            }
        }
    }
}

fn parse_video_results(v: &serde_json::Value, out: &mut Vec<MediaItem>) {
    if let Some(sections) = v
        .pointer("/contents/twoColumnSearchResultsRenderer/primaryContents/sectionListRenderer/contents")
        .and_then(|s| s.as_array())
    {
        for sec in sections {
            if let Some(items) = sec.pointer("/itemSectionRenderer/contents").and_then(|i| i.as_array()) {
                for item in items {
                    let Some(vr) = item.pointer("/videoRenderer") else {
                        continue;
                    };
                    let Some(vid) = vr.get("videoId").and_then(|x| x.as_str()) else {
                        continue;
                    };
                    let title = vr
                        .pointer("/title/runs/0/text")
                        .and_then(|x| x.as_str())
                        .unwrap_or("Unknown")
                        .to_string();
                    let artist = vr
                        .pointer("/ownerText/runs/0/text")
                        .and_then(|x| x.as_str())
                        .unwrap_or("Unknown Channel")
                        .to_string();
                    let duration = vr
                        .pointer("/lengthText/simpleText")
                        .and_then(|x| x.as_str())
                        .unwrap_or("LIVE")
                        .to_string();
                    let thumb = vr
                        .pointer("/thumbnail/thumbnails/0/url")
                        .and_then(|x| x.as_str())
                        .map(|s| s.to_string());

                    out.push(MediaItem {
                        video_id: vid.to_string(),
                        title,
                        artist,
                        duration,
                        is_music: false,
                        thumbnail_url: thumb,
                    });
                }
            }
        }
    }
}
