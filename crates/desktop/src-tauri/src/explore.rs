use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ArtistRef {
    pub name: String,
    pub browse_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TrackItem {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artists: Vec<ArtistRef>,
    pub duration: Option<String>,
    pub thumbnail_url: Option<String>,
    pub rank: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GenreChip {
    pub title: String,
    pub browse_id: String,
    pub params: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlaylistCard {
    pub browse_id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub cover: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ExploreHub {
    pub genres: Vec<GenreChip>,
    pub trending: Vec<TrackItem>,
    pub new_videos: Vec<TrackItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GenreSection {
    pub title: String,
    pub kind: String, // "tracks" | "playlists"
    pub tracks: Vec<TrackItem>,
    pub playlists: Vec<PlaylistCard>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GenreDetail {
    pub title: String,
    pub sections: Vec<GenreSection>,
}

async fn ytmusic_browse(
    browse_id: &str,
    params: Option<&str>,
    hl: &str,
    gl: &str,
) -> Result<Value, String> {
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;

    let mut context = json!({
        "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": "1.20260101.01.00",
            "hl": hl,
            "gl": gl
        }
    });

    if gl == "ID" {
        context["request"] = json!({ "internalExperimentFlags": [] });
    }

    let mut body = json!({
        "context": context,
        "browseId": browse_id
    });

    if let Some(p) = params {
        if !p.trim().is_empty() {
            body["params"] = json!(p);
        }
    }

    let res = client
        .post("https://music.youtube.com/youtubei/v1/browse")
        .header("Content-Type", "application/json")
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0")
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !res.status().is_success() {
        return Err(format!("YT Music browse HTTP {}", res.status()));
    }

    res.json::<Value>().await.map_err(|e| e.to_string())
}

fn best_thumb(v: &Value) -> Option<String> {
    let candidates = [
        v.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails"),
        v.pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails"),
        v.pointer("/thumbnail/thumbnails"),
        v.pointer("/thumbnail/croppedSquareThumbnailRenderer/thumbnail/thumbnails"),
    ];

    for c in candidates.into_iter().flatten() {
        if let Some(arr) = c.as_array() {
            if let Some(url) = arr
                .last()
                .and_then(|item| item.get("url"))
                .and_then(|u| u.as_str())
                .map(str::trim)
                .filter(|u| !u.is_empty())
            {
                let fixed = if url.starts_with("//") {
                    format!("https:{}", url)
                } else {
                    url.to_string()
                };
                return Some(fixed);
            }
        }
    }
    None
}

fn runs_text(v: Option<&Value>) -> String {
    v.and_then(|x| x.get("runs"))
        .and_then(|a| a.as_array())
        .map(|runs| {
            runs.iter()
                .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default()
}

fn extract_artists(flex_cols: &[Value]) -> Vec<ArtistRef> {
    let mut out = Vec::new();
    for col in flex_cols.iter().skip(1) {
        let Some(runs) = col
            .get("musicResponsiveListItemFlexColumnRenderer")
            .and_then(|r| r.get("text"))
            .and_then(|t| t.get("runs"))
            .and_then(|a| a.as_array())
        else {
            continue;
        };
        for r in runs {
            let name = r.get("text").and_then(|t| t.as_str()).unwrap_or("").trim();
            if name.is_empty() || name == " & " || name == ", " || name == " • " {
                continue;
            }
            let browse_id = r
                .get("navigationEndpoint")
                .and_then(|n| n.get("browseEndpoint"))
                .and_then(|b| b.get("browseId"))
                .and_then(|id| id.as_str())
                .filter(|id| id.starts_with("UC"))
                .map(|s| s.to_string());
            if browse_id.is_some() {
                out.push(ArtistRef {
                    name: name.to_string(),
                    browse_id,
                });
            }
        }
    }
    out
}

fn parse_list_track(item: &Value, rank: Option<usize>) -> Option<TrackItem> {
    let r = item.get("musicResponsiveListItemRenderer")?;
    let video_id = r
        .get("playlistItemData")
        .and_then(|d| d.get("videoId"))
        .and_then(|v| v.as_str())
        .or_else(|| {
            r.get("overlay")
                .and_then(|o| o.get("musicItemThumbnailOverlayRenderer"))
                .and_then(|o| o.get("content"))
                .and_then(|c| c.get("musicPlayButtonRenderer"))
                .and_then(|p| p.get("playNavigationEndpoint"))
                .and_then(|n| n.get("watchEndpoint"))
                .and_then(|w| w.get("videoId"))
                .and_then(|v| v.as_str())
        })?;

    let flex_cols = r
        .get("flexColumns")
        .and_then(|f| f.as_array())
        .cloned()
        .unwrap_or_default();

    let title = flex_cols
        .first()
        .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        .and_then(|c| c.get("text"))
        .map(|t| runs_text(Some(t)))
        .unwrap_or_default();

    if title.is_empty() {
        return None;
    }

    let artists = extract_artists(&flex_cols);
    let artist = if !artists.is_empty() {
        artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        flex_cols
            .get(1)
            .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
            .and_then(|c| c.get("text"))
            .map(|t| runs_text(Some(t)))
            .unwrap_or_else(|| "Unknown".to_string())
    };

    let duration = r
        .get("fixedColumns")
        .and_then(|f| f.as_array())
        .and_then(|a| a.first())
        .and_then(|c| c.get("musicResponsiveListItemFixedColumnRenderer"))
        .and_then(|c| c.get("text"))
        .map(|t| runs_text(Some(t)))
        .filter(|s| !s.is_empty());

    let thumbnail_url = best_thumb(r);

    Some(TrackItem {
        id: video_id.to_string(),
        title,
        artist,
        artists,
        duration,
        thumbnail_url,
        rank,
    })
}

fn parse_two_row_item(item: &Value) -> (Option<TrackItem>, Option<PlaylistCard>) {
    let Some(r) = item.get("musicTwoRowItemRenderer") else {
        return (None, None);
    };

    let title = runs_text(r.get("title"));
    if title.is_empty() {
        return (None, None);
    }

    let subtitle = runs_text(r.get("subtitle"));
    let cover = best_thumb(r);

    let nav = r.get("navigationEndpoint");
    if let Some(vid) = nav
        .and_then(|n| n.get("watchEndpoint"))
        .and_then(|w| w.get("videoId"))
        .and_then(|v| v.as_str())
    {
        let artist = subtitle
            .split('•')
            .next()
            .unwrap_or("Unknown")
            .trim()
            .to_string();
        return (
            Some(TrackItem {
                id: vid.to_string(),
                title,
                artist: artist.clone(),
                artists: vec![ArtistRef {
                    name: artist,
                    browse_id: None,
                }],
                duration: None,
                thumbnail_url: cover,
                rank: None,
            }),
            None,
        );
    }

    if let Some(bid) = nav
        .and_then(|n| n.get("browseEndpoint"))
        .and_then(|b| b.get("browseId"))
        .and_then(|v| v.as_str())
    {
        return (
            None,
            Some(PlaylistCard {
                browse_id: bid.to_string(),
                title,
                subtitle: if subtitle.is_empty() {
                    None
                } else {
                    Some(subtitle)
                },
                cover,
            }),
        );
    }

    (None, None)
}

fn extract_shelves(root: &Value) -> Vec<Value> {
    let mut shelves = Vec::new();
    let contents = root
        .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(|c| c.as_array());

    if let Some(arr) = contents {
        for c in arr {
            if c.get("carouselShelfRenderer").is_some()
                || c.get("musicCarouselShelfRenderer").is_some()
                || c.get("musicShelfRenderer").is_some()
                || c.get("gridRenderer").is_some()
            {
                shelves.push(c.clone());
            }
        }
    }
    shelves
}

fn collect_genre_buttons(v: &Value, out: &mut Vec<GenreChip>) {
    match v {
        Value::Object(map) => {
            if let Some(btn) = map.get("musicNavigationButtonRenderer") {
                let title = runs_text(btn.get("buttonText"));
                let ep = btn
                    .get("clickCommand")
                    .and_then(|c| c.get("browseEndpoint"));
                let browse_id = ep
                    .and_then(|e| e.get("browseId"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("FEmusic_moods_and_genres")
                    .to_string();
                let params = ep
                    .and_then(|e| e.get("params"))
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string());
                if !title.is_empty() && !out.iter().any(|g| g.title == title) {
                    out.push(GenreChip {
                        title,
                        browse_id,
                        params,
                    });
                }
            }
            for val in map.values() {
                collect_genre_buttons(val, out);
            }
        }
        Value::Array(arr) => {
            for val in arr {
                collect_genre_buttons(val, out);
            }
        }
        _ => {}
    }
}

#[tauri::command]
pub async fn get_explore_hub(hl: String, gl: String) -> Result<ExploreHub, String> {
    let root = ytmusic_browse("FEmusic_explore", None, &hl, &gl).await?;
    let shelves = extract_shelves(&root);

    let mut hub = ExploreHub::default();

    collect_genre_buttons(&root, &mut hub.genres);

    if hub.genres.is_empty() {
        if let Ok(mg_root) = ytmusic_browse("FEmusic_moods_and_genres", None, &hl, &gl).await {
            collect_genre_buttons(&mg_root, &mut hub.genres);
        }
    }

    for shelf in shelves {
        if let Some(carousel) = shelf.get("musicCarouselShelfRenderer") {
            let header_title = runs_text(
                carousel
                    .pointer("/header/musicCarouselShelfBasicRenderer/title"),
            )
            .to_lowercase();
            let contents = carousel
                .get("contents")
                .and_then(|a| a.as_array())
                .cloned()
                .unwrap_or_default();

            let is_video = header_title.contains("video") || header_title.contains("baru");
            for (i, it) in contents.iter().enumerate() {
                if let Some(tr) = parse_list_track(it, Some(i + 1)) {
                    if is_video {
                        hub.new_videos.push(tr);
                    } else {
                        hub.trending.push(tr);
                    }
                } else if let (Some(tr), _) = parse_two_row_item(it) {
                    if is_video {
                        hub.new_videos.push(tr);
                    } else {
                        hub.trending.push(tr);
                    }
                }
            }
        }

        if let Some(ms) = shelf.get("musicShelfRenderer") {
            let contents = ms
                .get("contents")
                .and_then(|a| a.as_array())
                .cloned()
                .unwrap_or_default();
            for (i, it) in contents.iter().enumerate() {
                if let Some(tr) = parse_list_track(it, Some(i + 1)) {
                    hub.trending.push(tr);
                }
            }
        }
    }

    Ok(hub)
}

#[tauri::command]
pub async fn get_mood_genre_detail(
    browse_id: Option<String>,
    params: Option<String>,
    hl: String,
    gl: String,
) -> Result<GenreDetail, String> {
    let bid = browse_id.unwrap_or_else(|| "FEmusic_moods_and_genres".to_string());
    let root = ytmusic_browse(&bid, params.as_deref(), &hl, &gl).await?;

    let title = root
        .pointer("/header/musicHeaderRenderer/title")
        .map(|t| runs_text(Some(t)))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Genre".to_string());

    let mut sections = Vec::new();
    for shelf in extract_shelves(&root) {
        if let Some(carousel) = shelf.get("musicCarouselShelfRenderer") {
            let sec_title = runs_text(
                carousel.pointer("/header/musicCarouselShelfBasicRenderer/title"),
            );
            let contents = carousel
                .get("contents")
                .and_then(|a| a.as_array())
                .cloned()
                .unwrap_or_default();

            let mut tracks = Vec::new();
            let mut playlists = Vec::new();
            for (i, it) in contents.iter().enumerate() {
                if let Some(tr) = parse_list_track(it, Some(i + 1)) {
                    tracks.push(tr);
                } else {
                    let (tr, pl) = parse_two_row_item(it);
                    if let Some(t) = tr {
                        tracks.push(t);
                    }
                    if let Some(p) = pl {
                        playlists.push(p);
                    }
                }
            }

            if !playlists.is_empty() && tracks.is_empty() {
                sections.push(GenreSection {
                    title: if sec_title.is_empty() {
                        "Playlists".to_string()
                    } else {
                        sec_title
                    },
                    kind: "playlists".to_string(),
                    tracks: vec![],
                    playlists,
                });
            } else if !tracks.is_empty() {
                sections.push(GenreSection {
                    title: if sec_title.is_empty() {
                        "Songs".to_string()
                    } else {
                        sec_title
                    },
                    kind: "tracks".to_string(),
                    tracks,
                    playlists: vec![],
                });
            }
        } else if let Some(grid) = shelf.get("gridRenderer") {
            let sec_title = runs_text(grid.pointer("/header/gridHeaderRenderer/title"));
            let items = grid
                .get("items")
                .and_then(|a| a.as_array())
                .cloned()
                .unwrap_or_default();
            let mut playlists = Vec::new();
            for it in &items {
                if let (_, Some(pl)) = parse_two_row_item(it) {
                    playlists.push(pl);
                }
            }
            if !playlists.is_empty() {
                sections.push(GenreSection {
                    title: if sec_title.is_empty() {
                        "Playlists".to_string()
                    } else {
                        sec_title
                    },
                    kind: "playlists".to_string(),
                    tracks: vec![],
                    playlists,
                });
            }
        }
    }

    Ok(GenreDetail { title, sections })
}

#[tauri::command]
pub async fn get_browse_playlist(
    browse_id: String,
    hl: String,
    gl: String,
) -> Result<Vec<TrackItem>, String> {
    let root = ytmusic_browse(&browse_id, None, &hl, &gl).await?;
    let mut tracks = Vec::new();

    let contents = root
        .pointer("/contents/twoColumnBrowseResultsRenderer/secondaryContents/sectionListRenderer/contents/0/musicPlaylistShelfRenderer/contents")
        .and_then(|a| a.as_array())
        .or_else(|| {
            root.pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents/0/musicShelfRenderer/contents")
                .and_then(|a| a.as_array())
        });

    if let Some(arr) = contents {
        for (i, item) in arr.iter().enumerate() {
            if let Some(tr) = parse_list_track(item, Some(i + 1)) {
                tracks.push(tr);
            }
        }
    }

    Ok(tracks)
}