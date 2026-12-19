use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::OnceLock;

const YTM_BASE: &str = "https://music.youtube.com/youtubei/v1";

fn shared_client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(Client::new)
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ArtistRef {
    pub name: String,
    pub browse_id: Option<String>,
    pub channel_url: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MediaItem {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artists: Vec<ArtistRef>,
    pub duration: Option<String>,
    pub thumbnail_url: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AlbumSummary {
    pub name: String,
    pub browse_id: Option<String>,
    pub cover: Option<String>,
    pub tracks: Vec<MediaItem>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ArtistProfile {
    pub name: String,
    pub browse_id: Option<String>,
    pub channel_url: Option<String>,
    pub description: Option<String>,
    pub thumbnail_url: Option<String>,
    pub top_tracks: Vec<MediaItem>,
    pub albums: Vec<AlbumSummary>,
}

fn build_context(hl: &str, gl: &str) -> Value {
    let lang = if hl.trim().is_empty() { "id" } else { hl.trim() };
    let region = if gl.trim().is_empty() {
        if lang == "id" { "ID" } else { "US" }
    } else {
        gl.trim()
    };
    json!({
        "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": "1.20261201.01.00",
            "hl": lang,
            "gl": region.to_uppercase()
        }
    })
}

async fn ytm_post(client: &Client, endpoint: &str, body: Value) -> Result<Value, String> {
    let url = format!("{}/{}?prettyPrint=false", YTM_BASE, endpoint);
    let res = client
        .post(&url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36",
        )
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Network error: {}", e))?;

    if !res.status().is_success() {
        return Err(format!("YT Music HTTP {}", res.status()));
    }
    res.json::<Value>()
        .await
        .map_err(|e| format!("JSON parse error: {}", e))
}

fn pick_best_thumb(val: &Value) -> Option<String> {
    val.as_array()
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .map(|s| s.to_string())
}

fn parse_runs_artists(runs: &Value) -> (String, Vec<ArtistRef>) {
    let mut artists = Vec::new();
    let mut names = Vec::new();

    if let Some(arr) = runs.as_array() {
        for r in arr {
            let text = match r.get("text").and_then(|t| t.as_str()) {
                Some(t) => t.trim(),
                None => continue,
            };
            if text.is_empty() || matches!(text, "," | "&" | "•" | "feat." | "ft." | "x") {
                continue;
            }
            let browse_id = r
                .pointer("/navigationEndpoint/browseEndpoint/browseId")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let page_type = r
                .pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
                .and_then(|v| v.as_str())
                .unwrap_or("");

            if page_type == "MUSIC_PAGE_TYPE_ARTIST"
                || browse_id
                    .as_deref()
                    .map(|b| b.starts_with("UC"))
                    .unwrap_or(false)
            {
                let channel_url = browse_id
                    .as_ref()
                    .map(|id| format!("https://music.youtube.com/channel/{}", id));
                names.push(text.to_string());
                artists.push(ArtistRef {
                    name: text.to_string(),
                    browse_id,
                    channel_url,
                });
            }
        }
    }

    (names.join(", "), artists)
}

fn parse_music_item(item: &Value) -> Option<MediaItem> {
    let renderer = item.get("musicResponsiveListItemRenderer")?;
    let video_id = renderer
        .pointer("/playlistItemData/videoId")
        .or_else(|| {
            renderer.pointer(
                "/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId",
            )
        })
        .and_then(|v| v.as_str())?
        .to_string();

    let flex_cols = renderer.get("flexColumns")?.as_array()?;
    let title = flex_cols
        .first()
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs/0/text"))
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown")
        .to_string();

    let sub_runs = flex_cols
        .get(1)
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs"))
        .unwrap_or(&Value::Null);

    let (artist_joined, artists) = parse_runs_artists(sub_runs);
    let artist = if artist_joined.is_empty() {
        sub_runs
            .pointer("/0/text")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string()
    } else {
        artist_joined
    };

    let thumbnail_url = renderer
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .and_then(pick_best_thumb);

    let duration = sub_runs
        .as_array()
        .and_then(|arr| arr.last())
        .and_then(|r| r.get("text"))
        .and_then(|v| v.as_str())
        .filter(|s| s.contains(':'))
        .map(|s| s.to_string());

    Some(MediaItem {
        id: video_id,
        title,
        artist,
        artists,
        duration,
        thumbnail_url,
        album: None,
        genre: None,
    })
}

fn parse_playlist_panel_item(item: &Value) -> Option<MediaItem> {
    let r = item.get("playlistPanelVideoRenderer")?;
    let video_id = r.get("videoId").and_then(|v| v.as_str())?.to_string();
    let title = r
        .pointer("/title/runs/0/text")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown")
        .to_string();

    let byline = r.pointer("/longBylineText/runs").unwrap_or(&Value::Null);
    let (artist_joined, artists) = parse_runs_artists(byline);
    let artist = if artist_joined.is_empty() {
        byline
            .pointer("/0/text")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string()
    } else {
        artist_joined
    };

    let duration = r
        .pointer("/lengthText/runs/0/text")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let thumbnail_url = r.pointer("/thumbnail/thumbnails").and_then(pick_best_thumb);

    Some(MediaItem {
        id: video_id,
        title,
        artist,
        artists,
        duration,
        thumbnail_url,
        album: None,
        genre: None,
    })
}

pub async fn search_songs(query: &str, hl: &str, gl: &str) -> Result<Vec<MediaItem>, String> {
    let client = shared_client();
    let body = json!({
        "context": build_context(hl, gl),
        "query": query,
        "params": "EgWKAQIIAWoKEAkQBRAKEAMQBA=="
    });
    let data = ytm_post(client, "search", body).await?;
    let mut results = Vec::new();

    if let Some(tabs) = data
        .pointer("/contents/tabbedSearchResultsRenderer/tabs")
        .and_then(|v| v.as_array())
    {
        for tab in tabs {
            if let Some(sections) = tab
                .pointer("/tabRenderer/content/sectionListRenderer/contents")
                .and_then(|v| v.as_array())
            {
                for sec in sections {
                    if let Some(items) = sec
                        .pointer("/musicShelfRenderer/contents")
                        .and_then(|v| v.as_array())
                    {
                        for it in items {
                            if let Some(track) = parse_music_item(it) {
                                results.push(track);
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(results)
}

pub async fn fetch_artist_profile(
    browse_id: &str,
    hl: &str,
    gl: &str,
) -> Result<ArtistProfile, String> {
    let client = shared_client();
    let body = json!({
        "context": build_context(hl, gl),
        "browseId": browse_id
    });
    let data = ytm_post(client, "browse", body).await?;

    let header = data
        .pointer("/header/musicImmersiveHeaderRenderer")
        .or_else(|| data.pointer("/header/musicVisualHeaderRenderer"))
        .ok_or("Artist header not found")?;

    let name = header
        .pointer("/title/runs/0/text")
        .and_then(|v| v.as_str())
        .unwrap_or("Artist")
        .to_string();

    let description = header
        .pointer("/description/runs/0/text")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let thumbnail_url = header
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .and_then(pick_best_thumb);

    let mut top_tracks = Vec::new();
    let mut albums = Vec::new();

    if let Some(sections) = data
        .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(|v| v.as_array())
    {
        for sec in sections {
            if let Some(items) = sec
                .pointer("/musicShelfRenderer/contents")
                .and_then(|v| v.as_array())
            {
                for it in items {
                    if let Some(track) = parse_music_item(it) {
                        top_tracks.push(track);
                    }
                }
            }
            if let Some(carousel_items) = sec
                .pointer("/musicCarouselShelfRenderer/contents")
                .and_then(|v| v.as_array())
            {
                for ci in carousel_items {
                    if let Some(card) = ci.get("musicTwoRowItemRenderer") {
                        let alb_title = card
                            .pointer("/title/runs/0/text")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let alb_id = card
                            .pointer("/navigationEndpoint/browseEndpoint/browseId")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        let cover = card
                            .pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails")
                            .and_then(pick_best_thumb);
                        if !alb_title.is_empty() && alb_id.is_some() {
                            albums.push(AlbumSummary {
                                name: alb_title,
                                browse_id: alb_id,
                                cover,
                                tracks: Vec::new(),
                            });
                        }
                    }
                }
            }
        }
    }

    Ok(ArtistProfile {
        name,
        browse_id: Some(browse_id.to_string()),
        channel_url: Some(format!("https://music.youtube.com/channel/{}", browse_id)),
        description,
        thumbnail_url,
        top_tracks,
        albums,
    })
}

pub async fn fetch_up_next(video_id: &str, hl: &str, gl: &str) -> Result<Vec<MediaItem>, String> {
    let client = shared_client();
    let payloads = vec![
        json!({
            "context": build_context(hl, gl),
            "videoId": video_id,
            "playlistId": format!("RDAMVM{}", video_id),
            "isAudioOnly": true
        }),
        json!({
            "context": build_context(hl, gl),
            "videoId": video_id,
            "isAudioOnly": true
        }),
    ];

    for body in payloads {
        let data = ytm_post(client, "next", body).await?;
        let mut results = Vec::new();
        if let Some(items) = data
            .pointer("/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs/0/tabRenderer/content/musicQueueRenderer/content/playlistPanelRenderer/contents")
            .and_then(|v| v.as_array())
        {
            for it in items {
                if let Some(track) = parse_playlist_panel_item(it) {
                    results.push(track);
                }
            }
        }
        if !results.is_empty() {
            return Ok(results);
        }
    }
    Ok(Vec::new())
}

pub async fn fetch_trending_mix(
    hl: &str,
    gl: &str,
    seed_queries: &[String],
) -> Result<Vec<MediaItem>, String> {
    let client = shared_client();
    let region: String = if gl.trim().is_empty() {
        if hl == "id" { "ID" } else { "US" }.to_string()
    } else {
        gl.trim().to_uppercase()
    };

    let mut merged: Vec<MediaItem> = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // 1. Jika ada seed dari riwayat/genre (mis. rock / artis sering diputar), ambil dulu sebagian
    for q in seed_queries.iter().take(2) {
        let clean = q.trim();
        if clean.is_empty() {
            continue;
        }
        if let Ok(hits) = search_songs(clean, hl, &region).await {
            for tr in hits.into_iter().take(8) {
                if seen.insert(tr.id.clone()) {
                    merged.push(tr);
                    if merged.len() >= 12 {
                        break;
                    }
                }
            }
        }
        if merged.len() >= 12 {
            break;
        }
    }

    // 2. Ambil chart YT Music (FEmusic_charts) untuk viral sesuai region
    if let Ok(charts) = ytm_post(
        client,
        "browse",
        json!({
            "context": build_context(hl, &region),
            "browseId": "FEmusic_charts"
        }),
    )
    .await
    {
        if let Some(sections) = charts
            .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
            .and_then(|v| v.as_array())
        {
            for sec in sections {
                if let Some(items) = sec
                    .pointer("/musicShelfRenderer/contents")
                    .and_then(|v| v.as_array())
                {
                    for it in items {
                        if let Some(track) = parse_music_item(it) {
                            if seen.insert(track.id.clone()) {
                                merged.push(track);
                                if merged.len() >= 20 {
                                    return Ok(merged);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Fallback viral sesuai region negara asal (ID -> Indonesia, lainnya -> negara gl)
    let viral_q = if region == "ID" {
        "lagu viral indonesia 2026"
    } else {
        "viral hits 2026"
    };
    if let Ok(hits) = search_songs(viral_q, hl, &region).await {
        for tr in hits {
            if seen.insert(tr.id.clone()) {
                merged.push(tr);
                if merged.len() >= 20 {
                    break;
                }
            }
        }
    }

    Ok(merged)
}