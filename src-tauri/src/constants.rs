//! Shared constants for Intense Media Downloader (by Intense Softwares).

pub const APP_NAME: &str = "Intense Media Downloader";
pub const COMPANY_NAME: &str = "Intense Softwares";
/// Private compatibility alias for one-time migration of legacy app data.
pub const LEGACY_APP_NAME: &str = "SpotifYT";
pub const APP_VERSION: &str = "6.0.0";
pub const DISTRIBUTION_CHANNEL: &str = if cfg!(feature = "microsoft-store") {
    "microsoft_store"
} else {
    "github"
};
pub const REPO_URL: &str = "https://github.com/IntenseSoftwares/IntenseMediaDownloader";
pub const WEBSITE_URL: &str = "https://intensesoftwares.github.io/IntenseSoftwares/";
pub const PLAY_STORE_GROUP_URL: &str = "https://groups.google.com/g/intensemediadownloader";
pub const PLAY_STORE_TESTING_URL: &str =
    "https://play.google.com/apps/testing/com.intensesoftwares.intensemediadownloader";
pub const PLAY_STORE_LISTING_URL: &str =
    "https://play.google.com/store/apps/details?id=com.intensesoftwares.intensemediadownloader";
pub const UPDATER_LATEST_JSON_URL: &str =
    "https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/latest.json";
pub const USER_AGENT: &str =
    "IntenseMediaDownloader/6.0.0 (https://intensesoftwares.github.io/IntenseSoftwares/; desktop-media-manager)";
pub const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub const SUPPORTED_OUTPUT_FORMATS: &[&str] = &["mp3", "m4a", "aac", "opus", "flac", "wav"];
pub const SUPPORTED_VIDEO_CONTAINERS: &[&str] = &["mp4", "mkv", "webm"];
pub const MP3_BITRATES_KBPS: &[u32] = &[64, 96, 128, 192, 256, 320];
pub const ALL_AUDIO_EXTENSIONS: &[&str] = &["mp3", "m4a", "aac", "opus", "ogg", "flac", "wav"];
pub const IMPORT_FILE_EXTENSIONS: &[&str] = &["json", "csv", "m3u", "m3u8"];
pub const BULK_IMPORT_FILE_EXTENSIONS: &[&str] =
    &["zip", "html", "htm", "json", "txt", "md", "csv"];

pub const LOSSY_FORMATS: &[&str] = &["mp3", "m4a", "aac", "opus", "ogg", "wma", "webm", "vorbis"];
pub const LOSSLESS_FORMATS: &[&str] = &[
    "flac",
    "alac",
    "wavpack",
    "ape",
    "tta",
    "tak",
    "truehd",
    "mlp",
    "wav",
    "aiff",
    "wv",
    "pcm",
    "pcm_s16le",
    "pcm_s24le",
    "pcm_s32le",
    "pcm_f32le",
    "pcm_s16be",
    "pcm_s24be",
    "pcm_u8",
];

pub const DEFAULT_FILENAME_TEMPLATE: &str = "{artists} - {title}";
pub const DEFAULT_PLAYLIST_FOLDER_TEMPLATE: &str = "{playlist_title}";
pub const DEFAULT_CHANNEL_FOLDER_TEMPLATE: &str = "{channel_name}";
pub const DEFAULT_RELEASE_FOLDER_TEMPLATE: &str = "{channel_name}/{release_title}";
pub const DEFAULT_VIDEO_FILENAME_TEMPLATE: &str = "{title} - {channel}";

pub const PRESERVED_QUALIFIERS: &[&str] = &[
    "taylor's version",
    "from the vault",
    "remastered",
    "remaster",
    "live",
    "acoustic",
    "deluxe",
    "expanded edition",
    "radio edit",
    "single version",
    "album version",
    "extended mix",
    "original mix",
    "demo",
    "unplugged",
    "mono",
    "stereo",
    "anniversary edition",
    "special edition",
    "bonus track",
];

pub const NEGATIVE_VERSION_TERMS: &[&str] = &[
    "karaoke",
    "tribute",
    "nightcore",
    "sped up",
    "slowed",
    "reverb",
    "8d audio",
    "bass boosted",
    "instrumental",
    "cover",
    "parody",
    "reacts",
    "reaction",
    "tutorial",
    "lesson",
    "ringtone",
    "loop",
    "1 hour",
];

pub const SPOTIFY_HOSTS: &[&str] = &["open.spotify.com", "play.spotify.com", "spotify.link"];
pub const SPOTIFY_RESOURCE_TYPES: &[&str] =
    &["track", "album", "playlist", "artist", "episode", "show"];

pub const YOUTUBE_CHANNEL_TABS: &[&str] = &[
    "releases",
    "playlists",
    "videos",
    "shorts",
    "streams",
    "live",
    "podcasts",
    "featured",
    "about",
    "channels",
    "community",
    "search",
];

pub const DEFAULT_MATCH_AUTO_THRESHOLD: f64 = 0.90;
pub const DEFAULT_MATCH_REVIEW_THRESHOLD: f64 = 0.55;

pub const LOG_CATEGORIES: &[&str] = &[
    "system", "resolver", "cache", "enricher", "matcher", "download", "ytdlp", "youtube", "ffmpeg",
    "tagger", "artwork", "icon", "verify", "library", "auth", "deps", "settings", "updater",
    "notify", "direct", "import", "universal", "converter", "social", "device_connect",
];

pub const MUSICBRAINZ_MIN_INTERVAL_MS: u64 = 1050;
pub const HTTP_DEFAULT_TIMEOUT_SECS: u64 = 20;

// Official & verified dependency endpoints
pub const YTDLP_STABLE_RELEASE_API: &str =
    "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";
pub const YTDLP_NIGHTLY_RELEASE_API: &str =
    "https://api.github.com/repos/yt-dlp/yt-dlp-nightly-builds/releases/latest";
pub const DENO_RELEASE_API: &str = "https://api.github.com/repos/denoland/deno/releases/latest";
pub const FFMPEG_RELEASE_API: &str =
    "https://api.github.com/repos/BtbN/FFmpeg-Builds/releases/latest";
pub const INTENSE_FFMPEG_URL: &str =
    "https://github.com/IntenseSoftwares/Intense-Projects-Libraries/releases/download/EXE/ffmpeg.exe";
pub const INTENSE_FFMPEG_SHA_URL: &str =
    "https://github.com/IntenseSoftwares/Intense-Projects-Libraries/releases/download/EXE/ffmpeg.exe.sha256";
pub const MIN_DENO_VERSION: &str = "2.0.0";
