//! File name extensions that AnonymiseFileNames keeps, even in a name with spaces.
//!
//! Source: written for Lyracord from general knowledge of widely used file types; no list was
//! copied. Single letters and endings that are mostly words or names (`doc`, `go`, `java`,
//! `swift`, `patch`, `log`, `key`, `ass`, `ai`, `md`, ...) are left out: such files keep their
//! ending only by the rule for unlisted endings. Types that are also a common given name, surname
//! or word are marked by standing in [`ALSO_NAMES`] instead of [`SINGLE`].

/// Two dot parts that together name one type, compared without regard to case.
pub(super) const DOUBLE: &[&str] = &[
    "tar.gz", "tar.xz", "tar.zst", "tar.bz2", "tar.lz", "tar.lz4", "tar.lzma", "tar.br", "user.js",
    "user.css",
];

/// One dot part, compared without regard to case, kept in any case.
pub(super) const SINGLE: &[&str] = &[
    // Images
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "bmp", "tif", "webp", "heic", "heif",
    "avif", "jxl", "svg", "svgz", "ico", "icns", "psd", "xcf", "kra", "cr2", "cr3", "nef", "arw",
    "dng", "orf", "rw2", "exr", "hdr", "tga", "qoi", // Video
    "mp4", "m4v", "mkv", "mov", "wmv", "webm", "flv", "mpg", "mpeg", "m2ts", "mts", "3gp", "ogv",
    "vob", // Audio
    "mp3", "m4a", "m4b", "aac", "flac", "wav", "ogg", "oga", "wma", "aif", "aiff", "alac",
    "wv", // Documents
    "pdf", "txt", "rtf", "odt", "ods", "odp", "odg", "docx", "xlsx", "xls", "xlsm", "pptx", "ppt",
    "csv", "tsv", "epub", "azw3", "djvu", "fb2", "eml", "vcf", "ics",
    // Archives and disk images
    "rar", "7z", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "lz4", "lzma", "dmg", "cpio",
    "rpm", "apk", "aab", "msi", "exe", "appimage", "flatpak", // Code and markup
    "rs", "py", "pyi", "ipynb", "js", "mjs", "cjs", "ts", "cts", "tsx", "jsx", "json", "jsonc",
    "json5", "cpp", "cc", "cxx", "hpp", "hxx", "hh", "cs", "kt", "kts", "rb", "php", "sh", "zsh",
    "ps1", "vbs", "pl", "hs", "exs", "clj", "cljs", "sql", "wasm", "html", "htm", "xhtml", "css",
    "scss", "xml", "xsl", "yaml", "yml", "toml", "cfg", "gradle", "cmake", "mk", "jl", "f90",
    "asm", "glsl", "hlsl", "wgsl", "rst", "adoc", // Data
    "sqlite", "sqlite3", "db", "ndjson", "jsonl", "geojson", "gpx", "kml", "kmz", "npy", "npz",
    "pkl", "h5", "hdf5", "dta", // Fonts
    "ttf", "otf", "ttc", "woff", "woff2", "eot", // Subtitles
    "srt", "vtt", "ssa", "sbv", "ttml", // Models and other common binary formats
    "stl", "obj", "fbx", "glb", "gltf", "3mf", "stp", "dwg", "dxf", "pem", "crt", "cer", "gpg",
    "asc", "ovpn",
];

/// One dot part that is also a common given name, surname or word, such as `Avi` or `Tiff`.
/// In a name with spaces it stays only when written all in lower or all in upper case.
pub(super) const ALSO_NAMES: &[&str] = &[
    "tiff", "avi", "opus", "midi", "amr", "mobi", "zip", "tar", "iso", "ipa", "bash", "vue",
    "svelte", "astro", "ini", "proto", "nix", "zig", "erl", "parquet", "avro", "blend", "torrent",
];
