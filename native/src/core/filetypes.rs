//! What kind of file a name is (the tree's badge and colour, and how Tern opens it): code and text open in the
//! editor, pictures in Tern's image view, everything else (audio, video, archives, fonts, documents, programs) on a
//! card with Quick Look, Open with Default App and Reveal in Finder. A name Tern does not know is told by its first
//! bytes (a zero byte or bytes that are not UTF-8 text: not text), as VS Code does. A lookup only: no memory to speak of.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind { Code, Markup, Data, Text, Image, Audio, Video, Archive, Font, Document, #[default] Binary }

impl Kind {
    /// Opened in the editor.
    pub fn is_text(self) -> bool { matches!(self, Kind::Code | Kind::Markup | Kind::Data | Kind::Text) }
    pub fn word(self) -> &'static str {
        match self { Kind::Code => "Source code", Kind::Markup => "Markup", Kind::Data => "Data or settings", Kind::Text => "Text", Kind::Image => "Image", Kind::Audio => "Audio",
            Kind::Video => "Video", Kind::Archive => "Archive", Kind::Font => "Font", Kind::Document => "Document", Kind::Binary => "Program or binary data" }
    }
    pub fn colour(self) -> u32 {
        match self { Kind::Code => 0x6fa8ff, Kind::Markup => 0xf08aa0, Kind::Data => 0xf2b66d, Kind::Text => 0x98a0b0, Kind::Image => 0x5fcf9a, Kind::Audio => 0xd98ad9,
            Kind::Video => 0xe08a63, Kind::Archive => 0xf2c76d, Kind::Font => 0xb794f6, Kind::Document => 0x5fb3e0, Kind::Binary => 0x7f8796 }
    }
}

const CODE: &[&str] = &["c", "h", "cpp", "cc", "cxx", "c++", "hpp", "hh", "hxx", "ino", "cs", "csx", "go", "rs", "swift", "m", "mm", "kt", "kts", "java", "scala", "sc", "groovy",
    "gradle", "clj", "cljs", "cljc", "edn", "ex", "exs", "erl", "hrl", "hs", "lhs", "elm", "ml", "mli", "fs", "fsx", "fsi", "dart", "lua", "pl", "pm", "t", "r", "jl", "nim", "zig",
    "v", "vala", "d", "f", "f90", "f95", "f03", "for", "cob", "cbl", "ada", "adb", "ads", "pas", "pp", "lisp", "lsp", "el", "scm", "ss", "rkt", "asm", "s", "sol", "vy", "move",
    "cairo", "tf", "tfvars", "hcl", "nix", "rb", "rake", "gemspec", "php", "phtml", "py", "pyi", "pyx", "pxd", "ipynb", "js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts", "vue",
    "svelte", "astro", "coffee", "sh", "bash", "zsh", "fish", "ksh", "csh", "ps1", "psm1", "psd1", "bat", "cmd", "awk", "sed", "vim", "wat", "cu", "cuh", "metal", "glsl", "vert",
    "frag", "geom", "comp", "hlsl", "wgsl", "shader", "proto", "thrift", "graphql", "gql", "prisma", "sql", "pgsql", "plsql", "psql", "mysql", "cql", "sparql", "rq", "cmake",
    "mk", "mak", "ninja", "bzl", "bazel", "star", "dockerfile", "containerfile", "applescript", "scpt", "ahk", "au3", "tcl", "pro", "qml", "gd", "gdscript", "hx", "re", "rei",
    "res", "resi", "purs", "idr", "agda", "lean", "coq", "thy", "sml", "sig", "fut", "odin", "jai", "mojo", "gleam", "roc", "pony", "cr", "raku", "rakumod", "p6", "pm6", "bal",
    "ballerina", "abap", "apex", "cls", "trigger", "vb", "vbs", "bas", "frm", "fsproj", "csproj", "vbproj", "sln", "xaml", "razor", "cshtml", "vhd", "vhdl", "sv", "svh", "vh",
    "nut", "wren", "jsonnet", "libsonnet", "dhall", "cue", "rego", "pkl", "bicep", "zsh-theme", "nu", "elv", "xonsh"];
const MARKUP: &[&str] = &["html", "htm", "xhtml", "shtml", "xml", "xsd", "xsl", "xslt", "dtd", "rss", "atom", "svg", "css", "scss", "sass", "less", "styl", "pcss", "postcss",
    "md", "mdx", "markdown", "mdown", "mkd", "rst", "adoc", "asciidoc", "tex", "ltx", "sty", "cls-tex", "bib", "org", "textile", "wiki", "twig", "liquid", "hbs", "handlebars",
    "mustache", "ejs", "pug", "jade", "haml", "slim", "njk", "jinja", "jinja2", "j2", "tmpl", "tpl", "gohtml", "erb", "blade", "jsp", "asp", "aspx", "vm", "ftl", "soy", "mjml", "typ"];
const DATA: &[&str] = &["json", "jsonc", "json5", "jsonl", "ndjson", "geojson", "topojson", "har", "webmanifest", "yaml", "yml", "toml", "ini", "cfg", "conf", "config", "cnf",
    "env", "properties", "props", "csv", "tsv", "psv", "plist", "lock", "editorconfig", "gitignore", "gitattributes", "gitmodules", "gitkeep", "dockerignore", "npmrc", "nvmrc",
    "yarnrc", "babelrc", "eslintrc", "eslintignore", "prettierrc", "prettierignore", "stylelintrc", "browserslistrc", "htaccess", "htpasswd", "reg", "desktop", "service",
    "socket", "timer", "mount", "target", "nginx", "vhost", "pem", "crt", "cer", "csr", "key", "pub", "asc", "gpg", "sig-text", "kdl", "ron", "neon", "hjson", "avsc", "xcconfig",
    "pbxproj", "entitlements", "strings", "stringsdict", "resx", "po", "pot", "arb", "xliff", "xlf", "ics", "vcf", "gpx", "kml", "srt", "vtt", "sub", "ass", "cue-sheet", "m3u",
    "m3u8", "pls", "map", "har-json", "tfstate", "http", "rest"];
const TEXT: &[&str] = &["txt", "text", "log", "out", "err", "diff", "patch", "rej", "orig", "bak", "tmp", "nfo", "readme", "license", "authors", "changelog", "todo", "me", "1", "man"];
const IMAGE: &[&str] = &["png", "jpg", "jpeg", "jpe", "jfif", "gif", "webp", "bmp", "ico", "cur", "icns", "tif", "tiff", "heic", "heif", "avif", "jxl", "psd", "psb", "ai",
    "eps", "raw", "cr2", "cr3", "nef", "arw", "orf", "rw2", "dng", "xcf", "sketch", "fig", "kra", "exr", "hdr", "tga", "dds", "pbm", "pgm", "ppm", "pnm", "qoi", "apng"];
const AUDIO: &[&str] = &["mp3", "wav", "wave", "flac", "aac", "m4a", "m4b", "m4p", "ogg", "oga", "opus", "aiff", "aif", "aifc", "caf", "wma", "mid", "midi", "amr", "ape", "wv",
    "alac", "ac3", "dts", "au", "snd", "ra", "mka", "spx", "weba"];
const VIDEO: &[&str] = &["mp4", "m4v", "mov", "qt", "avi", "mkv", "webm", "wmv", "flv", "f4v", "mpg", "mpeg", "mpe", "m2v", "3gp", "3g2", "ogv", "vob", "mxf", "rm", "rmvb",
    "asf", "divx", "hevc", "m2ts", "ts-video"];
const ARCHIVE: &[&str] = &["zip", "tar", "gz", "tgz", "bz2", "tbz", "tbz2", "xz", "txz", "zst", "tzst", "7z", "rar", "jar", "war", "ear", "aar", "apk", "aab", "xapk", "ipa",
    "dmg", "pkg", "mpkg", "deb", "rpm", "iso", "img", "cab", "lz", "lzma", "lz4", "z", "whl", "egg", "gem", "nupkg", "crate", "vsix", "xpi", "crx", "snap", "flatpak",
    "appimage", "msi", "msix", "appx", "sit", "sitx", "cpio", "ar", "shar", "br", "svgz"];
const FONT: &[&str] = &["ttf", "otf", "woff", "woff2", "eot", "fon", "fnt", "ttc", "dfont", "pfb", "pfm", "afm"];
const DOCUMENT: &[&str] = &["pdf", "doc", "docx", "dot", "dotx", "xls", "xlsx", "xlsm", "xlsb", "xlt", "ppt", "pptx", "pps", "ppsx", "odt", "ods", "odp", "odg", "rtf", "pages",
    "numbers", "epub", "mobi", "azw", "azw3", "djvu", "xps", "oxps", "one", "vsd", "vsdx", "mpp", "pub-doc", "indd", "idml", "afdesign", "afphoto"];
const BINARY: &[&str] = &["exe", "dll", "so", "dylib", "a", "o", "obj", "lib", "bin", "dat", "class", "pyc", "pyo", "pyd", "wasm", "db", "sqlite", "sqlite3", "db3", "mdb",
    "accdb", "frm-db", "ibd", "myd", "myi", "node", "pdb", "ilk", "exp", "elf", "out-bin", "ko", "sys", "drv", "efi", "rom", "hex", "srec", "dex", "odex", "oat", "art", "so-1",
    "pak", "bundle", "car", "nib", "storyboardc", "mlmodel", "mlmodelc", "onnx", "pt", "pth", "ckpt", "safetensors", "gguf", "ggml", "h5", "hdf5", "npy", "npz", "pkl-bin",
    "pickle", "parquet", "avro", "orc", "feather", "arrow", "tflite", "pb", "keystore", "jks", "p12", "pfx", "der", "realm", "ldb", "sst", "rdb", "dump", "core", "swp", "swo", "ds_store"];

/// Names that say their kind without an extension, or despite it.
fn by_name(n: &str) -> Option<(&'static str, Kind)> {
    Some(match n {
        "dockerfile" | "containerfile" => ("DKR", Kind::Code), "makefile" | "gnumakefile" | "bsdmakefile" => ("MK", Kind::Code), "cmakelists.txt" => ("CMK", Kind::Code),
        "gemfile" | "rakefile" | "podfile" | "fastfile" | "appfile" | "brewfile" | "vagrantfile" | "guardfile" | "dangerfile" => ("RB", Kind::Code),
        "jenkinsfile" => ("JNK", Kind::Code), "procfile" => ("PRC", Kind::Data), "justfile" => ("JST", Kind::Code), "tiltfile" => ("BZL", Kind::Code),
        "go.mod" | "go.sum" | "go.work" => ("GO", Kind::Data), "cargo.lock" | "package-lock.json" | "yarn.lock" | "pnpm-lock.yaml" | "composer.lock" | "gemfile.lock" | "poetry.lock" => ("LCK", Kind::Data), "bun.lockb" => ("LCK", Kind::Binary),
        "license" | "licence" | "copying" | "notice" | "authors" | "contributors" | "readme" | "changelog" | "changes" | "history" | "todo" => ("TXT", Kind::Text),
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".dockerignore" | ".npmignore" | ".editorconfig" | ".npmrc" | ".nvmrc" | ".prettierrc" | ".eslintrc" | ".babelrc" => ("CFG", Kind::Data),
        ".ds_store" => ("BIN", Kind::Binary),
        _ => return None,
    })
}

/// The badge text for an extension: Tern's usual short names, else the extension itself (at most 3 letters).
fn label(ext: &str) -> String {
    let fixed = match ext {
        "json" | "jsonc" | "json5" => "{ }", "javascript" | "mjs" | "cjs" | "jsx" => "JS", "typescript" | "mts" | "cts" => "TS", "markdown" | "mdx" => "MD", "yaml" => "YML",
        "toml" => "TML", "java" => "JVA", "kts" => "KT", "properties" => "PRP", "htm" | "xhtml" => "HTM", "bash" | "zsh" | "fish" => "SH", "jpeg" | "jpe" | "jfif" => "JPG",
        "tiff" => "TIF", "aiff" | "aifc" => "AIF", "mpeg" => "MPG", "woff2" => "WF2", "gz" | "tgz" => "GZ", "sqlite3" | "sqlite" => "SQL", "mpe" => "MPG", "webp" => "WBP", "heic" | "heif" => "HEI", "flac" => "FLC", "docx" | "dotx" => "DOC", "xlsx" | "xlsm" | "xlsb" => "XLS", "pptx" | "ppsx" => "PPT", "epub" => "EPB", "woff" => "WOF", "jsonl" | "ndjson" => "JSL", "yml" => "YML", "html" => "HTM", "tsx" => "TSX", "scss" | "sass" => "SCS", "less" => "LES", "svelte" => "SVL", "astro" => "AST", "kotlin" => "KT", "swift" => "SWF", "dart" => "DRT", "lock" => "LCK", "conf" | "config" | "cfg" | "cnf" => "CFG", "plist" => "PLS", "xcconfig" => "XCC", "cpp" | "cxx" | "cc" | "c++" => "C++",
        "hpp" | "hh" | "hxx" => "H++", "dockerfile" => "DKR", "ipynb" => "NB", _ => "",
    };
    if !fixed.is_empty() { return fixed.to_string() }
    ext.chars().take(3).collect::<String>().to_uppercase()
}

/// (badge text, kind) for a file name, or None when only its content can tell.
pub fn of(path: &str) -> Option<(String, Kind)> {
    let orig = path.rsplit('/').next().unwrap_or(path);
    // Bazel's files are named in capitals (a program called "build" is not one)
    if matches!(orig, "BUILD" | "WORKSPACE" | "BUCK" | "BUILD.bazel" | "WORKSPACE.bazel" | "MODULE.bazel") { return Some(("BZL".into(), Kind::Code)) }
    let n = orig.to_lowercase();
    if let Some((l, k)) = by_name(&n) { return Some((l.to_string(), k)) }
    if n.ends_with(".blade.php") { return Some(("BLD".into(), Kind::Markup)) }
    if n == ".env" || n.starts_with(".env.") { return Some(("ENV".into(), Kind::Data)) }
    let ext = n.rsplit_once('.').map(|(b, e)| if b.is_empty() { "" } else { e }).unwrap_or("");
    if ext.is_empty() { return None }
    let k = [(CODE, Kind::Code), (MARKUP, Kind::Markup), (DATA, Kind::Data), (TEXT, Kind::Text), (IMAGE, Kind::Image), (AUDIO, Kind::Audio), (VIDEO, Kind::Video),
        (ARCHIVE, Kind::Archive), (FONT, Kind::Font), (DOCUMENT, Kind::Document), (BINARY, Kind::Binary)].into_iter().find(|(l, _)| l.contains(&ext)).map(|x| x.1)?;
    Some((label(ext), k))
}

/// Not text: a zero byte, or bytes that are not UTF-8, in the first 8 KB (a cut-off last character is fine).
pub fn looks_binary(head: &[u8]) -> bool {
    let b = &head[..head.len().min(8192)];
    if b.contains(&0) { return true }
    match std::str::from_utf8(b) { Ok(_) => false, Err(e) => e.error_len().is_some() || e.valid_up_to() + 4 < b.len() }
}

/// A local file's kind: by its name, else by its first bytes (a file Tern cannot read counts as text: the editor
/// says why). Images Tern shows itself are the ones GPUI can draw.
pub fn kind_of_file(path: &str) -> Kind {
    if let Some((_, k)) = of(path) { return k }
    let mut head = [0u8; 8192];
    let n = std::fs::File::open(path).and_then(|mut f| { use std::io::Read; f.read(&mut head) }).unwrap_or(0);
    if looks_binary(&head[..n]) { Kind::Binary } else { Kind::Text }
}
/// Pictures drawn in Tern's image view (others of kind Image open on the card).
pub fn tern_draws(path: &str) -> bool {
    let n = path.to_lowercase();
    ["png", "jpg", "jpeg", "jpe", "jfif", "gif", "webp", "bmp", "ico", "tif", "tiff"].iter().any(|e| n.ends_with(&format!(".{e}")))
}
/// Pictures larger than this on disk are not drawn (decoded whole into memory and sent to the GPU): the card instead.
pub const DRAW_MAX: u64 = 30 * 1024 * 1024;
/// Never text, whatever is inside (a file of another machine with such a name gets the card; others are asked for).
pub fn surely_binary(k: Kind) -> bool { matches!(k, Kind::Audio | Kind::Video | Kind::Archive | Kind::Font | Kind::Document | Kind::Binary | Kind::Image) }

/// "1.4 MB"
pub fn size_words(n: u64) -> String {
    let f = n as f64;
    if n < 1024 { format!("{n} bytes") } else if f < 1024. * 1024. { format!("{:.0} KB", f / 1024.) } else if f < 1024. * 1024. * 1024. { format!("{:.1} MB", f / 1048576.) } else { format!("{:.2} GB", f / 1073741824.) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_tell_their_kind() {
        assert_eq!(of("/a/song.mp3"), Some(("MP3".into(), Kind::Audio)));
        assert_eq!(of("/a/clip.MOV").unwrap().1, Kind::Video);
        assert_eq!(of("/a/x.ts").unwrap(), ("TS".into(), Kind::Code), "TypeScript, not a video stream");
        assert_eq!(of("/a/Dockerfile").unwrap().1, Kind::Code);
        assert_eq!(of("/a/.env.local").unwrap().0, "ENV");
        assert_eq!(of("/a/view.blade.php").unwrap().0, "BLD");
        assert_eq!(of("/a/font.woff2").unwrap(), ("WF2".into(), Kind::Font));
        for e in [CODE, MARKUP, DATA, TEXT, IMAGE, AUDIO, VIDEO, ARCHIVE, FONT, DOCUMENT, BINARY].concat() { assert!(label(e).chars().count() <= 3, "{e}: {}", label(e)); }
        assert_eq!(of("/a/report.PDF").unwrap().1, Kind::Document);
        assert_eq!(of("/a/logo.svg").unwrap().1, Kind::Markup, "SVG is text first, as in VS Code");
        assert_eq!(of("/a/bun.lockb").unwrap().1, Kind::Binary);
        assert_eq!(of("/a/build"), None, "a program called build: by content");
        assert_eq!(of("/a/BUILD").unwrap().0, "BZL");
        assert_eq!(of("/a/data.json").unwrap().0, "{ }");
        assert_eq!(of("/a/.hidden"), None, "a dot file with no known name: by content");
        assert_eq!(of("/a/noext"), None);
        assert!(of("/a/app.wasm").is_some_and(|x| !x.1.is_text()) && of("/a/main.go").is_some_and(|x| x.1.is_text()));
        // every list entry is told the same way (no extension in two kinds)
        let all: Vec<&str> = [CODE, MARKUP, DATA, TEXT, IMAGE, AUDIO, VIDEO, ARCHIVE, FONT, DOCUMENT, BINARY].concat();
        let mut seen = std::collections::HashSet::new();
        for e in &all { assert!(seen.insert(*e), "{e} is in two kinds"); }
        assert!(all.len() > 400, "{}", all.len());
    }
    #[test]
    fn content_tells_text_from_binary() {
        assert!(!looks_binary(b"hello\nworld\n"));
        assert!(!looks_binary("héllo — ✓".as_bytes()));
        assert!(looks_binary(b"ID3\x04\x00\x00\x00"), "mp3 header");
        assert!(looks_binary(&[0xff, 0xfb, 0x90, 0x64, 0x41, 0xfe, 0xff, 0xc0, 0x10, 0x20]), "not UTF-8");
        let mut cut = "abc é".as_bytes().to_vec(); cut.pop();
        assert!(!looks_binary(&cut), "a character cut at 8 KB is still text");
        let dir = std::env::temp_dir().join(format!("tern-ft-{}", std::process::id())); std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("noext"), b"\x00\x01binary").unwrap(); std::fs::write(dir.join("notes"), "plain").unwrap();
        assert_eq!(kind_of_file(&dir.join("noext").to_string_lossy()), Kind::Binary);
        assert_eq!(kind_of_file(&dir.join("notes").to_string_lossy()), Kind::Text);
        assert_eq!(size_words(1536), "2 KB"); assert_eq!(size_words(5 * 1048576), "5.0 MB");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
