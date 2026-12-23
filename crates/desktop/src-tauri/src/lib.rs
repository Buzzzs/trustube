pub mod explore;
pub mod innertube;

use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
#[cfg(not(target_os = "android"))]
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;
use tauri::Manager;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LyricsPayload {
    pub synced: Option<String>,
    pub plain: Option<String>,
}

fn http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| e.to_string())
}

fn shared_api_client() -> Result<&'static reqwest::Client, String> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| http_client(15))
        .as_ref()
        .map_err(|e| e.clone())
}

#[cfg(not(target_os = "android"))]
fn apply_clean_python_env(cmd: &mut Command) {
    cmd.env_remove("PYTHONHOME")
        .env_remove("PYTHONPATH")
        .env_remove("PYTHONEXECUTABLE");
}

#[cfg(target_os = "linux")]
fn apply_webkit_workarounds() {
    for (k, v) in [
        ("WEBKIT_DISABLE_DMABUF_RENDERER", "1"),
        ("WEBKIT_DISABLE_COMPOSITING_MODE", "1"),
    ] {
        if std::env::var_os(k).is_none() {
            unsafe {
                std::env::set_var(k, v);
            }
        }
    }
}

fn sanitize_cache_key(input: &str) -> String {
    let clean: String = input
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if clean.is_empty() {
        "track".to_string()
    } else {
        clean
    }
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

#[cfg(not(target_os = "android"))]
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

    let mut cmd = Command::new("yt-dlp");
    apply_clean_python_env(&mut cmd);
    cmd.args(&args);

    let out = cmd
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

#[cfg(target_os = "android")]
async fn resolve_android_stream_url(video_id: &str) -> Result<String, String> {
    let client = shared_api_client()?;

    let clients: [(&str, &str, &str, serde_json::Value, &str); 4] = [
        (
            "TVHTML5_SIMPLY_EMBEDDED_PLAYER",
            "2.0",
            "Mozilla/5.0 (PlayStation; PlayStation 5/2.26) AppleWebKit/605.1.15 (KHTML, like Gecko)",
            serde_json::json!({}),
            "https://www.youtube.com",
        ),
        (
            "MWEB",
            "2.20250101.01.00",
            "Mozilla/5.0 (Linux; Android 14; Mobile) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36",
            serde_json::json!({
                "platform": "MOBILE"
            }),
            "https://m.youtube.com",
        ),
        (
            "WEB_EMBEDDED_PLAYER",
            "1.20250101.01.00",
            "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36",
            serde_json::json!({}),
            "https://www.youtube.com",
        ),
        (
            "ANDROID",
            "19.29.37",
            "com.google.android.youtube/19.29.37 (Linux; U; Android 14; Pixel 8 Build/AP2A.240905.003) gzip",
            serde_json::json!({
                "osName": "Android",
                "osVersion": "14",
                "androidSdkVersion": 34
            }),
            "https://www.youtube.com",
        ),
    ];

    let mut errs: Vec<String> = Vec::new();

    for (client_name, client_version, user_agent, extra, origin) in clients {
        let mut client_obj = serde_json::json!({
            "clientName": client_name,
            "clientVersion": client_version,
            "hl": "id",
            "gl": "ID"
        });
        if let (Some(dst), Some(src)) = (client_obj.as_object_mut(), extra.as_object()) {
            for (k, v) in src {
                dst.insert(k.clone(), v.clone());
            }
        }

        let mut body = serde_json::json!({
            "videoId": video_id,
            "context": { "client": client_obj },
            "playbackContext": {
                "contentPlaybackContext": { "html5Preference": "HTML5_PREF_WANTS" }
            },
            "contentCheckOk": true,
            "racyCheckOk": true
        });

        if client_name == "TVHTML5_SIMPLY_EMBEDDED_PLAYER" || client_name == "WEB_EMBEDDED_PLAYER" {
            body["context"]["thirdParty"] = serde_json::json!({
                "embedUrl": format!("https://www.youtube.com/embed/{}", video_id)
            });
        }

        let Ok(resp) = client
            .post("https://www.youtube.com/youtubei/v1/player")
            .query(&[("prettyPrint", "false")])
            .header("Content-Type", "application/json")
            .header("User-Agent", user_agent)
            .header("Origin", origin)
            .header("Referer", origin)
            .json(&body)
            .send()
            .await
        else {
            errs.push(format!("{}: req err", client_name));
            continue;
        };

        let status = resp.status();
        if !status.is_success() {
            errs.push(format!("{}: HTTP {}", client_name, status.as_u16()));
            continue;
        }

        let Ok(json) = resp.json::<serde_json::Value>().await else {
            errs.push(format!("{}: json err", client_name));
            continue;
        };

        if let Some(st) = json
            .get("playabilityStatus")
            .and_then(|s| s.get("status"))
            .and_then(|s| s.as_str())
        {
            if st != "OK" {
                let reason = json
                    .get("playabilityStatus")
                    .and_then(|s| s.get("reason"))
                    .and_then(|r| r.as_str())
                    .unwrap_or("unplayable");
                errs.push(format!("{}: {} ({})", client_name, st, reason));
                continue;
            }
        }

        if let Some(streaming) = json.get("streamingData") {
            let mut candidates: Vec<(i64, String)> = Vec::new();
            for key in ["adaptiveFormats", "formats"] {
                if let Some(arr) = streaming.get(key).and_then(|a| a.as_array()) {
                    for fmt in arr {
                        let Some(url) = fmt.get("url").and_then(|u| u.as_str()) else {
                            continue;
                        };
                        let mime = fmt.get("mimeType").and_then(|m| m.as_str()).unwrap_or("");
                        let bitrate = fmt.get("bitrate").and_then(|b| b.as_i64()).unwrap_or(0);
                        if mime.starts_with("audio/mp4") {
                            candidates.push((bitrate + 1_000_000, url.to_string()));
                        } else if mime.starts_with("audio/") {
                            candidates.push((bitrate + 500_000, url.to_string()));
                        } else if key == "formats" && mime.starts_with("video/mp4") {
                            candidates.push((bitrate, url.to_string()));
                        }
                    }
                }
            }
            candidates.sort_by(|a, b| b.0.cmp(&a.0));
            if let Some((_, best)) = candidates.into_iter().next() {
                return Ok(best);
            }
        }

        errs.push(format!("{}: no direct url", client_name));
    }

    Err(errs.join(" | "))
}

#[tauri::command]
async fn get_stream_url(video_id: String) -> Result<String, String> {
    let vid = video_id.trim().to_string();
    if vid.is_empty() {
        return Err("Missing video_id".to_string());
    }

    #[cfg(target_os = "android")]
    {
        return resolve_android_stream_url(&vid).await;
    }

    #[cfg(not(target_os = "android"))]
    {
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
}

#[tauri::command]
async fn cache_audio_stream(
    app: tauri::AppHandle,
    track_id: String,
    stream_url: String,
) -> Result<String, String> {
    let cache_dir: PathBuf = app
        .path()
        .app_cache_dir()
        .map_err(|e| format!("cache dir error: {e}"))?
        .join("audio_cache");

    fs::create_dir_all(&cache_dir).map_err(|e| format!("mkdir error: {e}"))?;

    let key = sanitize_cache_key(&track_id);
    let final_path = cache_dir.join(format!("{key}.m4a"));
    let part_path = cache_dir.join(format!("{key}.m4a.part"));

    if final_path.exists() {
        if let Ok(meta) = fs::metadata(&final_path) {
            if meta.len() > 16_384 {
                return Ok(final_path.to_string_lossy().to_string());
            }
        }
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent("Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0")
        .build()
        .map_err(|e| format!("http client error: {e}"))?;

    let mut resp = client
        .get(&stream_url)
        .header("Referer", "https://music.youtube.com/")
        .header("Origin", "https://music.youtube.com")
        .send()
        .await
        .map_err(|e| format!("fetch error: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }

    let mut file = File::create(&part_path).map_err(|e| format!("create part error: {e}"))?;
    let mut total: u64 = 0;

    while let Some(chunk) = resp.chunk().await.map_err(|e| format!("chunk error: {e}"))? {
        file.write_all(&chunk)
            .map_err(|e| format!("write error: {e}"))?;
        total += chunk.len() as u64;
    }

    file.flush().map_err(|e| format!("flush error: {e}"))?;
    drop(file);

    if total < 16_384 {
        let _ = fs::remove_file(&part_path);
        return Err("stream too small or empty".to_string());
    }

    fs::rename(&part_path, &final_path).map_err(|e| format!("rename error: {e}"))?;
    Ok(final_path.to_string_lossy().to_string())
}

#[tauri::command]
async fn get_lyrics(title: String, artist: String) -> Result<LyricsPayload, String> {
    let client = shared_api_client()?;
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

fn sanitize_filename(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "track".to_string()
    } else {
        trimmed.to_string()
    }
}

#[tauri::command]
async fn download_media(
    app: tauri::AppHandle,
    video_id: String,
    title: String,
) -> Result<String, String> {
    let safe_title = sanitize_filename(&title);

    #[cfg(target_os = "android")]
    {
        use std::io::Write;
        use tauri::Manager;

        let stream_url = resolve_android_stream_url(video_id.trim()).await?;
        let client = http_client(60)?;
        let mut resp = client
            .get(&stream_url)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?;

        let out_dir = app
            .path()
            .app_data_dir()
            .map(|p| p.join("TrusTube"))
            .unwrap_or_else(|_| std::path::PathBuf::from("/storage/emulated/0/Download/TrusTube"));
        std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;

        let out_path = out_dir.join(format!("{}.m4a", safe_title));
        let tmp_path = out_dir.join(format!("{}.m4a.part", safe_title));
        let mut file = std::fs::File::create(&tmp_path).map_err(|e| e.to_string())?;

        let write_res: Result<(), String> = async {
            while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
                file.write_all(&chunk).map_err(|e| e.to_string())?;
            }
            file.flush().map_err(|e| e.to_string())?;
            Ok(())
        }
        .await;

        if let Err(err) = write_res {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err);
        }

        std::fs::rename(&tmp_path, &out_path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp_path);
            e.to_string()
        })?;
        return Ok(out_path.to_string_lossy().to_string());
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        let out_dir = format!("{}/Music/TrusTube", home);
        std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;

        let target = format!("{}/{}.%(ext)s", out_dir, safe_title);
        let url = format!("https://www.youtube.com/watch?v={}", video_id);

        let status = tauri::async_runtime::spawn_blocking(move || {
            let mut cmd = Command::new("yt-dlp");
            apply_clean_python_env(&mut cmd);
            cmd.args([
                "-x",
                "--audio-format",
                "m4a",
                "--no-warnings",
                "--extractor-args",
                "youtube:player_client=android,web_music",
                "-o",
                &target,
                &url,
            ]);
            cmd.status()
        })
        .await
        .map_err(|e| format!("Join error: {}", e))?
        .map_err(|e| format!("yt-dlp failed: {}", e))?;

        if !status.success() {
            return Err("Download failed".to_string());
        }
        Ok(out_dir)
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "linux")]
    apply_webkit_workarounds();

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            search_media,
            get_artist_profile,
            get_up_next,
            get_trending_mix,
            explore::get_explore_hub,
            explore::get_mood_genre_detail,
            explore::get_browse_playlist,
            get_stream_url,
            cache_audio_stream,
            get_lyrics,
            download_media
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}