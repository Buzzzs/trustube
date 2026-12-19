pub mod innertube;

use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LyricsPayload {
    pub synced: Option<String>,
    pub plain: Option<String>,
}

fn default_region(hl: &str) -> String {
    if hl.eq_ignore_ascii_case("id") {
        "ID".to_string()
    } else {
        "US".to_string()
    }
}

#[tauri::command]
async fn search_media(
    query: String,
    mode: Option<String>,
    hl: Option<String>,
    gl: Option<String>,
) -> Result<Vec<innertube::MediaItem>, String> {
    let _ = mode;
    let lang = hl.unwrap_or_else(|| "id".to_string());
    let region = gl.unwrap_or_else(|| default_region(&lang));
    innertube::search_songs(&query, &lang, &region).await
}

#[tauri::command]
async fn get_artist_profile(
    artist: Option<String>,
    browse_id: Option<String>,
    hl: Option<String>,
    gl: Option<String>,
) -> Result<innertube::ArtistProfile, String> {
    let lang = hl.unwrap_or_else(|| "id".to_string());
    let region = gl.unwrap_or_else(|| default_region(&lang));
    if let Some(id) = browse_id.filter(|s| !s.trim().is_empty()) {
        return innertube::fetch_artist_profile(id.trim(), &lang, &region).await;
    }
    let q = artist
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Missing browse_id or artist name".to_string())?;
    let hits = innertube::search_songs(&q, &lang, &region).await?;
    if let Some(found_id) = hits
        .iter()
        .flat_map(|t| t.artists.iter())
        .find(|a| a.name.eq_ignore_ascii_case(q.trim()))
        .and_then(|a| a.browse_id.clone())
    {
        return innertube::fetch_artist_profile(&found_id, &lang, &region).await;
    }
    Ok(innertube::ArtistProfile {
        name: q,
        browse_id: None,
        channel_url: None,
        description: None,
        thumbnail_url: hits.first().and_then(|t| t.thumbnail_url.clone()),
        top_tracks: hits,
        albums: Vec::new(),
    })
}

#[tauri::command]
async fn get_up_next(
    video_id: String,
    hl: Option<String>,
    gl: Option<String>,
) -> Result<Vec<innertube::MediaItem>, String> {
    let lang = hl.unwrap_or_else(|| "id".to_string());
    let region = gl.unwrap_or_else(|| default_region(&lang));
    let vid = video_id.trim();
    if vid.is_empty() {
        return Err("Missing video_id".to_string());
    }
    innertube::fetch_up_next(vid, &lang, &region).await
}

#[tauri::command]
async fn get_trending_mix(
    hl: Option<String>,
    gl: Option<String>,
    seed_queries: Option<Vec<String>>,
) -> Result<Vec<innertube::MediaItem>, String> {
    let lang = hl.unwrap_or_else(|| "id".to_string());
    let region = gl.unwrap_or_else(|| default_region(&lang));
    let seeds = seed_queries.unwrap_or_default();
    innertube::fetch_trending_mix(&lang, &region, &seeds).await
}

fn run_ytdlp_stream(url: &str, client_arg: Option<&str>) -> Result<String, String> {
    let mut args = vec![
        "-f",
        "bestaudio[ext=m4a]/bestaudio/best",
        "-g",
        "--no-warnings",
        "--no-playlist",
    ];
    let extractor_val;
    if let Some(pc) = client_arg {
        extractor_val = format!("youtube:player_client={}", pc);
        args.push("--extractor-args");
        args.push(&extractor_val);
    }
    args.push(url);

    let out = Command::new("yt-dlp")
        .args(&args)
        .output()
        .map_err(|e| format!("yt-dlp failed: {}", e))?;

    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let stream = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if stream.is_empty() {
        return Err("Empty stream URL".to_string());
    }
    Ok(stream)
}

#[tauri::command]
async fn get_stream_url(video_id: String) -> Result<String, String> {
    let vid = video_id.trim().to_string();
    if vid.is_empty() {
        return Err("Missing video_id".to_string());
    }
    let url = format!("https://www.youtube.com/watch?v={}", vid);

    tauri::async_runtime::spawn_blocking(move || {
        match run_ytdlp_stream(&url, Some("android,web_music")) {
            Ok(s) => Ok(s),
            Err(e1) => match run_ytdlp_stream(&url, None) {
                Ok(s) => Ok(s),
                Err(e2) => Err(format!("{} | fallback: {}", e1, e2)),
            },
        }
    })
    .await
    .map_err(|e| format!("Join error: {}", e))?
}

#[tauri::command]
async fn get_lyrics(title: String, artist: String) -> Result<LyricsPayload, String> {
    let client = reqwest::Client::new();
    let res = client
        .get("https://lrclib.net/api/get")
        .query(&[
            ("track_name", title.as_str()),
            ("artist_name", artist.as_str()),
        ])
        .header("User-Agent", "TrusTube/0.1")
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !res.status().is_success() {
        return Ok(LyricsPayload {
            synced: None,
            plain: None,
        });
    }
    let v: serde_json::Value = res.json().await.map_err(|e| e.to_string())?;
    Ok(LyricsPayload {
        synced: v
            .get("syncedLyrics")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string()),
        plain: v
            .get("plainLyrics")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string()),
    })
}

#[tauri::command]
async fn download_media(video_id: String, title: String) -> Result<String, String> {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    let out_dir = format!("{}/Music/TrusTube", home);
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;

    let safe_title: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let target = format!("{}/{}.%(ext)s", out_dir, safe_title.trim());
    let url = format!("https://www.youtube.com/watch?v={}", video_id);

    let status = tauri::async_runtime::spawn_blocking(move || {
        Command::new("yt-dlp")
            .args([
                "-x",
                "--audio-format",
                "m4a",
                "--no-warnings",
                "--extractor-args",
                "youtube:player_client=android,web_music",
                "-o",
                &target,
                &url,
            ])
            .status()
    })
    .await
    .map_err(|e| format!("Join error: {}", e))?
    .map_err(|e| format!("yt-dlp failed: {}", e))?;

    if !status.success() {
        return Err("Download failed".to_string());
    }
    Ok(out_dir)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            search_media,
            get_artist_profile,
            get_up_next,
            get_trending_mix,
            get_stream_url,
            get_lyrics,
            download_media
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}