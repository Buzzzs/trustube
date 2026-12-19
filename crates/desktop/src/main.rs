use trustube_core::{yt, SearchMode};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    println!("=== Tes Search Music (Radiohead Let Down) ===");
    let music = yt::search("Let Down Radiohead", SearchMode::Music).await?;
    for item in music.iter().take(3) {
        println!("🎵 {} — {} [{}] ({})", item.title, item.artist, item.duration, item.video_id);
    }

    println!("\n=== Tes Search Video (Rust tutorial) ===");
    let videos = yt::search("Rust tutorial", SearchMode::Video).await?;
    for item in videos.iter().take(3) {
        println!("🎬 {} — {} [{}] ({})", item.title, item.artist, item.duration, item.video_id);
    }

    Ok(())
}
