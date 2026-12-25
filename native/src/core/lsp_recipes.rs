//! Tern's own list of language helpers (language servers): for each language, which server, how Tern sets it up, and
//! what it needs to run. Written for Tern from what mason-registry (Apache-2.0) and the servers' own docs say; none
//! of mason's files are copied. Everything here runs where the project is (this Mac, a Tern Server, a codespace):
//! looking for a server (Tern's folder first, then the project's own copy, then the login shell's PATH, read once),
//! checking its runtime ("Node 18 or newer is needed for Intelephense"), and installing it into Tern's folder
//! (~/.tern/servers) with visible steps: never system-wide, never with sudo; downloads are checked against their
//! SHA-256. The window shows the steps and asks this machine (or the other one, host ops `lsp_install*`).
use serde_json::{json, Value};
#[cfg(test)]
use sha2::Digest;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use super::installs;

/// How a server is set up.
#[derive(Clone, Copy, Debug)]
pub enum Install {
    /// npm packages, into Tern's folder (`npm install --prefix ~/.tern/servers`)
    Npm(&'static [&'static str]),
    /// a Python package, into a virtualenv of its own in Tern's folder
    Pip(&'static str),
    /// `go install <module>@<version>`, its program into Tern's folder (GOBIN)
    Go(&'static str),
    /// `composer global require <package>`, with Tern's folder as Composer's home
    Composer(&'static str),
    /// a rustup component (the user's own toolchain), else a download
    Rustup(&'static str, &'static [Asset]),
    /// a release file for this system, checked against its SHA-256 and unpacked into Tern's folder
    Download(&'static [Asset]),
}
/// One release file: for which system (`macos` / `linux`, `aarch64` / `x86_64`, "" for any), where, its SHA-256,
/// how it is packed, and where the program is inside.
#[derive(Clone, Copy, Debug)]
pub struct Asset { pub os: &'static str, pub arch: &'static str, pub url: &'static str, pub sha256: &'static str, pub pack: Pack, pub bin: &'static str }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pack { Gz, Zip, TarGz, /** (0.9.1) the file itself (a .jar): kept as it is, at `bin` */ File }
/// A program a server needs, and the oldest version that works.
#[derive(Clone, Copy, Debug)]
pub struct Runtime { pub cmd: &'static str, pub name: &'static str, pub min: (u32, u32), pub url: &'static str }
pub const NODE: Runtime = Runtime { cmd: "node", name: "Node", min: (18, 0), url: "https://nodejs.org" };
pub const PYTHON: Runtime = Runtime { cmd: "python3", name: "Python", min: (3, 8), url: "https://www.python.org/downloads/" };
/// (0.18.2: what gopls v0.25 and Delve v1.28 are written for. An older Go fetched a newer one by itself to build them; now a newer Go is offered)
pub const GO: Runtime = Runtime { cmd: "go", name: "Go", min: (1, 27), url: "https://go.dev/dl/" };
pub const GO_DELVE: Runtime = Runtime { min: (1, 26), ..GO };
pub const PHP: Runtime = Runtime { cmd: "php", name: "PHP", min: (8, 2), url: "https://www.php.net/downloads" };
pub const JAVA: Runtime = Runtime { cmd: "java", name: "JDK", min: (21, 0), url: "https://adoptium.net" };

/// A language's helper.
#[derive(Clone, Copy, Debug)]
pub struct Recipe {
    /// the tool's name in Tern's list of installs (core/installs.rs), where its size, source and licence are
    pub id: &'static str,
    /// the server group (one server per project and group): also its key in Settings
    pub group: &'static str,
    /// the language(s), as Settings → Languages & Tools names them
    pub language: &'static str,
    /// the server's name
    pub label: &'static str,
    /// the programs that are this server, the preferred first, with their arguments
    pub bins: &'static [(&'static str, &'static [&'static str])],
    pub install: Install,
    pub runtime: Option<Runtime>,
    /// about its memory (shown in Settings)
    pub note: &'static str,
}

const RA: &[Asset] = &[
    Asset { os: "macos", arch: "aarch64", url: "https://github.com/rust-lang/rust-analyzer/releases/download/2026-12-14/rust-analyzer-aarch64-apple-darwin.gz", sha256: "ee92f8dc78d46b0e8929d18da8184f40f6e839c009a7bc1b64a3d4ad00ee9e4f", pack: Pack::Gz, bin: "rust-analyzer" },
    Asset { os: "macos", arch: "x86_64", url: "https://github.com/rust-lang/rust-analyzer/releases/download/2026-12-14/rust-analyzer-x86_64-apple-darwin.gz", sha256: "558f50537c3852ca9f911c08fbc9252def05aedfa45f9c0ad641e93b4eab04db", pack: Pack::Gz, bin: "rust-analyzer" },
    Asset { os: "linux", arch: "aarch64", url: "https://github.com/rust-lang/rust-analyzer/releases/download/2026-12-14/rust-analyzer-aarch64-unknown-linux-gnu.gz", sha256: "f09f3e77c07f928b9dc8d56589fb33104f8fe0a4c2a7ea8cf3984d33f3f34058", pack: Pack::Gz, bin: "rust-analyzer" },
    Asset { os: "linux", arch: "x86_64", url: "https://github.com/rust-lang/rust-analyzer/releases/download/2026-12-14/rust-analyzer-x86_64-unknown-linux-gnu.gz", sha256: "44c2436c03cc11c5d937bcb6724f7af28ee82912bc8dfd40d93d552b4f683584", pack: Pack::Gz, bin: "rust-analyzer" },
];
const CLANGD: &[Asset] = &[
    Asset { os: "macos", arch: "", url: "https://github.com/clangd/clangd/releases/download/23.1.0/clangd-mac-23.1.0.zip", sha256: "1082e6638223b785ca2daf0939f13afcd0bb95c84ee9a4bbaff4745365159253", pack: Pack::Zip, bin: "clangd_23.1.0/bin/clangd" },
    Asset { os: "linux", arch: "x86_64", url: "https://github.com/clangd/clangd/releases/download/23.1.0/clangd-linux-23.1.0.zip", sha256: "e53b1a96196095faedb7642cf64964f7fb9ad4a0c1f00dd2c172a3d9dcbafdfd", pack: Pack::Zip, bin: "clangd_23.1.0/bin/clangd" },
];
const JDTLS: &[Asset] = &[
    Asset { os: "", arch: "", url: "https://download.eclipse.org/jdtls/milestones/1.64.0/jdt-language-server-1.64.0-202612071418.tar.gz", sha256: "3621cbc4649c676873676bfde8bcf07bf3ed08da19e04bd98ab8aff5debdf6fd", pack: Pack::TarGz, bin: "plugins" },
];
/// (0.9.1) Kotlin LSP, the standalone archive of its GitHub release (kotlin-lsp/v271.3588.0): the macOS
/// `.sit` files are zip archives (as Homebrew's formula unpacks them), Linux's are tar.gz; each SHA-256 is the release's
/// own (`<file>.sha256` next to it). It brings its own Java (JetBrains Runtime 25, in `jbr/`): no JDK is needed to run
/// it; the project's JDK (Settings → Runtimes) is given to it as JAVA_HOME, for importing Gradle and Maven projects.
const KOTLIN: &[Asset] = &[
    Asset { os: "macos", arch: "aarch64", url: "https://download.jetbrains.com/language-server/kotlin-server/271.3588.0/kotlin-server-271.3588.0-aarch64.sit", sha256: "db72f02b4a70936133d66ffbe7540bbed1da3740ab4822dc6684edd04e51b296", pack: Pack::Zip, bin: "kotlin-server-271.3588.0/bin/intellij-server" },
    Asset { os: "macos", arch: "x86_64", url: "https://download.jetbrains.com/language-server/kotlin-server/271.3588.0/kotlin-server-271.3588.0.sit", sha256: "75685e727b7bb0adcc9d17d9a955d108e4bf6e6c19a6ec838d97315da50cb85a", pack: Pack::Zip, bin: "kotlin-server-271.3588.0/bin/intellij-server" },
    Asset { os: "linux", arch: "x86_64", url: "https://download.jetbrains.com/language-server/kotlin-server/271.3588.0/kotlin-server-271.3588.0.tar.gz", sha256: "0232cf959ff59e138c7ce2e8665018ca4622cad1088d63aa727e5b4f6ce73717", pack: Pack::TarGz, bin: "kotlin-server-271.3588.0/bin/intellij-server" },
    Asset { os: "linux", arch: "aarch64", url: "https://download.jetbrains.com/language-server/kotlin-server/271.3588.0/kotlin-server-271.3588.0-aarch64.tar.gz", sha256: "a31835754904fb6286a974bb415edbde971a19fb81646fd431601f57cf33ff52", pack: Pack::TarGz, bin: "kotlin-server-271.3588.0/bin/intellij-server" },
];

/// (0.18.2) PHPantom (MIT): one program, it answers Laravel and Blade itself. Pinned; the checksums are of the release's own files.
const PHPANTOM: &[Asset] = &[
    Asset { os: "macos", arch: "aarch64", url: "https://github.com/PHPantom-dev/phpantom_lsp/releases/download/1.1.0/phpantom_lsp-aarch64-apple-darwin.tar.gz", sha256: "7ce64bbb0aea4e421cbc055f1b5b0cde36eaeb0ccb14da235f136447d29c6b70", pack: Pack::TarGz, bin: "phpantom_lsp" },
    Asset { os: "macos", arch: "x86_64", url: "https://github.com/PHPantom-dev/phpantom_lsp/releases/download/1.1.0/phpantom_lsp-x86_64-apple-darwin.tar.gz", sha256: "6f66e490f41b2d013b3aba0abe60d5909af1a83f10417dc253a0dfbaebab7866", pack: Pack::TarGz, bin: "phpantom_lsp" },
    Asset { os: "linux", arch: "aarch64", url: "https://github.com/PHPantom-dev/phpantom_lsp/releases/download/1.1.0/phpantom_lsp-aarch64-unknown-linux-gnu.tar.gz", sha256: "888633fd40b9af4709338af7cc76a34e9096f4259812cd24911109af1d068c5f", pack: Pack::TarGz, bin: "phpantom_lsp" },
    Asset { os: "linux", arch: "x86_64", url: "https://github.com/PHPantom-dev/phpantom_lsp/releases/download/1.1.0/phpantom_lsp-x86_64-unknown-linux-gnu.tar.gz", sha256: "f374e72ebd51d5e991bb0e7e395ec3a49b3dc75f101e69e4743f908515e9d7e7", pack: Pack::TarGz, bin: "phpantom_lsp" },
];
/// (0.18.2) Pyrefly and ty (both MIT) work together for Python (`lsp_ask::better` says who answers what).
const PYREFLY: &[Asset] = &[
    Asset { os: "macos", arch: "aarch64", url: "https://github.com/pyrefly-org/pyrefly/releases/download/1.5.3/pyrefly-macos-arm64.tar.gz", sha256: "2b56872d1041d012c9cb996559035c2a33a7a08b9667e8ac456c552b385b490f", pack: Pack::TarGz, bin: "pyrefly" },
    Asset { os: "macos", arch: "x86_64", url: "https://github.com/pyrefly-org/pyrefly/releases/download/1.5.3/pyrefly-macos-x86_64.tar.gz", sha256: "7063d85e94203a1469f00fbcd2b2f8a6843eefffc11245e3a529a9a84017b00a", pack: Pack::TarGz, bin: "pyrefly" },
    Asset { os: "linux", arch: "aarch64", url: "https://github.com/pyrefly-org/pyrefly/releases/download/1.5.3/pyrefly-linux-arm64.tar.gz", sha256: "935e4189a97ae137746fe92c4e60099a4cc3dd3c09aa4a6bb4e1ac3a48c64d2b", pack: Pack::TarGz, bin: "pyrefly" },
    Asset { os: "linux", arch: "x86_64", url: "https://github.com/pyrefly-org/pyrefly/releases/download/1.5.3/pyrefly-linux-x86_64.tar.gz", sha256: "249cd42414923d4bf3df7db7f2f1d6bb7b2fd4d101389a1bf50844b10bd21f4f", pack: Pack::TarGz, bin: "pyrefly" },
];
const TY: &[Asset] = &[
    Asset { os: "macos", arch: "aarch64", url: "https://github.com/astral-sh/ty/releases/download/1.5.0/ty-aarch64-apple-darwin.tar.gz", sha256: "96d7d389ffea673a1e5e2c4123a47eb59ea5726af0ffa120f9f7e3925afc2d0b", pack: Pack::TarGz, bin: "ty-aarch64-apple-darwin/ty" },
    Asset { os: "macos", arch: "x86_64", url: "https://github.com/astral-sh/ty/releases/download/1.5.0/ty-x86_64-apple-darwin.tar.gz", sha256: "64919a4531c11e0af258d966fd0f87cb8e9db60d708885be50be695f2dce80ca", pack: Pack::TarGz, bin: "ty-x86_64-apple-darwin/ty" },
    Asset { os: "linux", arch: "aarch64", url: "https://github.com/astral-sh/ty/releases/download/1.5.0/ty-aarch64-unknown-linux-gnu.tar.gz", sha256: "c36bc9968dcc9dd8788bd220eef0b3d988e9e160cb4326ef43fb2796466eddd2", pack: Pack::TarGz, bin: "ty-aarch64-unknown-linux-gnu/ty" },
    Asset { os: "linux", arch: "x86_64", url: "https://github.com/astral-sh/ty/releases/download/1.5.0/ty-x86_64-unknown-linux-gnu.tar.gz", sha256: "de0fbbcdecc1de7c6afc6f27719e342786113836ee1dc493c998b5a311e95e2e", pack: Pack::TarGz, bin: "ty-x86_64-unknown-linux-gnu/ty" },
];
/// (0.18.2) The official Go, for a machine without one (or with one too old to build gopls): in Tern's folder, last on PATH.
const GO_SDK: &[Asset] = &[
    Asset { os: "macos", arch: "aarch64", url: "https://go.dev/dl/go1.27.5.darwin-arm64.tar.gz", sha256: "fc3e42ad253316ca380b8c79650e5949a2070035240bcba14020400eef19d2b0", pack: Pack::TarGz, bin: "go/bin/go" },
    Asset { os: "macos", arch: "x86_64", url: "https://go.dev/dl/go1.27.5.darwin-amd64.tar.gz", sha256: "830cfc7aa9cac957f03908131bee2a0e0e5d5b22f1596e2b5dcdd8740e1ee597", pack: Pack::TarGz, bin: "go/bin/go" },
    Asset { os: "linux", arch: "aarch64", url: "https://go.dev/dl/go1.27.5.linux-arm64.tar.gz", sha256: "6646f0fca41f88090aef3ebbfc2b93a80b33c329f16f8a140302809eea0ebbdb", pack: Pack::TarGz, bin: "go/bin/go" },
    Asset { os: "linux", arch: "x86_64", url: "https://go.dev/dl/go1.27.5.linux-amd64.tar.gz", sha256: "174b28eaedab04ef98bf14ee72d24122d14f66fcde618c76028b61d9f88fff91", pack: Pack::TarGz, bin: "go/bin/go" },
];
/// (0.18.2) golangci-lint, for projects with its config (core/golint.rs).
const GOLANGCI: &[Asset] = &[
    Asset { os: "macos", arch: "aarch64", url: "https://github.com/golangci/golangci-lint/releases/download/v2.16.0/golangci-lint-2.16.0-darwin-arm64.tar.gz", sha256: "8f3104e0d219eab74e020263cc3b7a19f5b8868bbf4778ccce2eaaa86bfe5bcf", pack: Pack::TarGz, bin: "golangci-lint-2.16.0-darwin-arm64/golangci-lint" },
    Asset { os: "macos", arch: "x86_64", url: "https://github.com/golangci/golangci-lint/releases/download/v2.16.0/golangci-lint-2.16.0-darwin-amd64.tar.gz", sha256: "7710ab59de86192b35ec8426689c2f872a76ee4bd9bb32d1b5250a46bcdbe073", pack: Pack::TarGz, bin: "golangci-lint-2.16.0-darwin-amd64/golangci-lint" },
    Asset { os: "linux", arch: "aarch64", url: "https://github.com/golangci/golangci-lint/releases/download/v2.16.0/golangci-lint-2.16.0-linux-arm64.tar.gz", sha256: "528fd13315d32c624407cbd1f8e0193cbb469c3911ff5c998fbc5a40091e1066", pack: Pack::TarGz, bin: "golangci-lint-2.16.0-linux-arm64/golangci-lint" },
    Asset { os: "linux", arch: "x86_64", url: "https://github.com/golangci/golangci-lint/releases/download/v2.16.0/golangci-lint-2.16.0-linux-amd64.tar.gz", sha256: "9bb2f6f4a1d527a30f4dbf185efcb6435e86578f3bef62eb0a476467ca15e758", pack: Pack::TarGz, bin: "golangci-lint-2.16.0-linux-amd64/golangci-lint" },
];
/// (0.18.2) What Django's own code does not say about its models, for Pyrefly and ty: given to them, never put into the project.
const DJANGO_STUBS: &[Asset] = &[
    Asset { os: "", arch: "", url: "https://files.pythonhosted.org/packages/04/47/9da25128418f78b87bffc5559340391d4377a9e9de6b4177794306828d1a/django_stubs-6.1.3-py3-none-any.whl", sha256: "e23bc1b9e700817d1f369bfea62016c55c1d9ad7bc9ba73d3a21fc2008797816", pack: Pack::Zip, bin: "django-stubs/__init__.pyi" },
];

/// The list. A language may have several engines: the first recipe of a group is the one Tern suggests, the others are a choice, and
/// whoever has one of them keeps it until they choose (`find`).
pub const RECIPES: &[Recipe] = &[
    Recipe { id: "phpantom", group: "php", language: "PHP, Laravel and Blade", label: "PHPantom", bins: &[("phpantom_lsp", &[])], install: Install::Download(PHPANTOM), runtime: None, note: "under 0.3 GB" },
    Recipe { id: "intelephense", group: "php", language: "PHP", label: "Intelephense", bins: &[("intelephense", &["--stdio"])], install: Install::Npm(&["intelephense@1.18.5"]), runtime: Some(NODE), note: "about 0.4–0.8 GB with vendor/" },
    Recipe { id: "laravel-lsp", group: "laravel", language: "Laravel (with PHP's)", label: "Laravel LSP", bins: &[("laravel-lsp", &[])], install: Install::Composer("laravel/lsp:0.0.32"), runtime: Some(PHP), note: "under 0.5 GB; only in projects with artisan" },
    Recipe { id: "vtsls", group: "ts", language: "TypeScript / JavaScript", label: "vtsls", bins: &[("vtsls", &["--stdio"]), ("typescript-language-server", &["--stdio"])], install: Install::Npm(&["@vtsls/language-server@0.2.9", "typescript@5.9.3"]), runtime: Some(NODE), note: "0.5–1.5 GB on large projects" },
    Recipe { id: "vue-ls", group: "vue", language: "Vue", label: "Vue language server", bins: &[("vue-language-server", &["--stdio"])], install: Install::Npm(&["@vue/language-server@2.2.12", "typescript@5.9.3"]), runtime: Some(NODE), note: "0.3–1 GB" },
    Recipe { id: "svelte-ls", group: "svelte", language: "Svelte", label: "Svelte language server", bins: &[("svelteserver", &["--stdio"])], install: Install::Npm(&["svelte-language-server@0.19.3"]), runtime: Some(NODE), note: "0.3–0.8 GB" },
    // (its limit is above the files of nearly every project: with its own, 2,000, usages were incomplete)
    Recipe { id: "pyrefly", group: "py", language: "Python", label: "Pyrefly", bins: &[("pyrefly", &["lsp", "--workspace-indexing-limit", "50000"])], install: Install::Download(PYREFLY), runtime: None, note: "0.3–0.6 GB on large projects" },
    Recipe { id: "ty", group: "ty", language: "Python (usages, rename, callers)", label: "ty", bins: &[("ty", &["server"])], install: Install::Download(TY), runtime: None, note: "under 0.3 GB; next to Pyrefly" },
    Recipe { id: "basedpyright", group: "py", language: "Python", label: "basedpyright", bins: &[("basedpyright-langserver", &["--stdio"]), ("pyright-langserver", &["--stdio"])], install: Install::Pip("basedpyright==1.40.3"), runtime: Some(PYTHON), note: "0.5–1.5 GB; checks open files only" },
    // (0.9.1) Ruff next to basedpyright for Python (lint diagnostics, Quick Fix, organize imports, formatting): `ruff
    // server`, the project's own Ruff first (its virtualenv's, the version its config is written for), else Tern's
    Recipe { id: "ruff", group: "ruff", language: "Python (lint, fixes, format)", label: "Ruff", bins: &[("ruff", &["server"])], install: Install::Pip("ruff==0.17.8"), runtime: Some(PYTHON), note: "under 0.1 GB; only in Python projects that configure Ruff, unless turned on" },
    Recipe { id: "gopls", group: "go", language: "Go", label: "gopls", bins: &[("gopls", &[])], install: Install::Go("golang.org/x/tools/gopls@v0.25.0"), runtime: Some(GO), note: "0.3–0.4 GB; up to 3.9 GB for a short time when it reads a project the first time" },
    Recipe { id: "rust-analyzer", group: "rs", language: "Rust", label: "rust-analyzer", bins: &[("rust-analyzer", &[])], install: Install::Rustup("rust-analyzer", RA), runtime: None, note: "the heaviest: 1.5–3 GB on a medium workspace, more on big ones" },
    Recipe { id: "jdtls", group: "java", language: "Java", label: "Eclipse JDT LS", bins: &[("jdtls", &[])], install: Install::Download(JDTLS), runtime: Some(JAVA), note: "0.8–1.5 GB (Java's own memory limit 1 GB)" },
    Recipe { id: "kotlin-lsp", group: "kt", language: "Kotlin", label: "Kotlin LSP", bins: &[("kotlin-lsp", &["--stdio"]), ("intellij-server", &["--stdio"]), ("kotlin-language-server", &[])], install: Install::Download(KOTLIN), runtime: None, note: "IDE-class memory: up to 2 GB (its own Java limit) and more while importing" },
    Recipe { id: "clangd", group: "c", language: "C / C++ / Objective-C", label: "clangd", bins: &[("clangd", &[])], install: Install::Download(CLANGD), runtime: None, note: "0.2–1 GB with its index" },
    Recipe { id: "css-ls", group: "css", language: "CSS / SCSS / Less", label: "CSS language server", bins: &[("vscode-css-language-server", &["--stdio"])], install: Install::Npm(&["vscode-langservers-extracted@4.10.0"]), runtime: Some(NODE), note: "under 0.1 GB" },
    Recipe { id: "html-ls", group: "html", language: "HTML", label: "HTML language server", bins: &[("vscode-html-language-server", &["--stdio"])], install: Install::Npm(&["vscode-langservers-extracted@4.10.0"]), runtime: Some(NODE), note: "under 0.1 GB" },
    Recipe { id: "json-ls", group: "json", language: "JSON", label: "JSON language server", bins: &[("vscode-json-language-server", &["--stdio"])], install: Install::Npm(&["vscode-langservers-extracted@4.10.0"]), runtime: Some(NODE), note: "under 0.1 GB" },
    Recipe { id: "yaml-ls", group: "yaml", language: "YAML", label: "YAML language server", bins: &[("yaml-language-server", &["--stdio"])], install: Install::Npm(&["yaml-language-server@1.25.0"]), runtime: Some(NODE), note: "under 0.2 GB" },
    Recipe { id: "bash-ls", group: "sh", language: "Bash / Shell", label: "Bash language server", bins: &[("bash-language-server", &["start"])], install: Install::Npm(&["bash-language-server@5.8.1"]), runtime: Some(NODE), note: "under 0.1 GB" },
];
/// (0.18.2) What an engine works with that is no engine: Go itself, Django's types; and what works beside one after a save.
pub const PARTS: &[Recipe] = &[
    Recipe { id: "go-sdk", group: "go-sdk", language: "Go", label: "Go", bins: &[("go", &["version"])], install: Install::Download(GO_SDK), runtime: None, note: "" },
    Recipe { id: "django-stubs", group: "django-stubs", language: "Django", label: "Django types", bins: &[], install: Install::Download(DJANGO_STUBS), runtime: None, note: "" },
    Recipe { id: "golangci-lint", group: super::golint::GROUP, language: "Go", label: "golangci-lint", bins: &[("golangci-lint", &["run"])], install: Install::Download(GOLANGCI), runtime: None, note: "" },
];
/// The engine Tern suggests for a group.
pub fn recipe(group: &str) -> Option<&'static Recipe> { RECIPES.iter().find(|r| r.group == group) }
pub fn recipe_id(id: &str) -> Option<&'static Recipe> { RECIPES.iter().chain(PARTS).find(|r| r.id == id) }
/// Every group once, in the list's order.
pub fn groups() -> impl Iterator<Item = &'static str> { RECIPES.iter().enumerate().filter(|(i, r)| !RECIPES[..*i].iter().any(|o| o.group == r.group)).map(|(_, r)| r.group) }
pub fn has_choice(group: &str) -> bool { RECIPES.iter().filter(|r| r.group == group).count() > 1 }
/// The engine the person chose for a group on this machine.
fn chosen_engine(group: &str) -> Option<&'static Recipe> { if !has_choice(group) { return None } installs::book().engine.get(group).and_then(|i| recipe_id(i)).filter(|r| r.group == group) }
/// The engine Install sets up here for a group: the chosen one, else the suggested one.
pub fn engine_here(group: &str) -> Option<&'static Recipe> { chosen_engine(group).or_else(|| recipe(group)) }
/// An engine, and what it is set up together with.
pub fn with_companions(id: &'static str) -> Vec<&'static str> { if id == "pyrefly" { vec!["pyrefly", "ty"] } else { vec![id] } }
/// The engine a program of a group is, by its name (a machine with an older Tern tells only the program).
pub fn product_of(group: &str, bin: &Path) -> Option<&'static Recipe> {
    let n = bin.file_name()?.to_string_lossy(); RECIPES.iter().filter(|r| r.group == group).find(|r| r.bins.iter().any(|b| b.0 == n)).or_else(|| recipe(group))
}
/// Which engine a folder's language has, once it was found (kept by `Hub::start`, never looked for here): what a file is given to
/// (Blade: PHPantom itself, or the Laravel helper next to another engine) and the names the window shows follow it.
static IN_USE: Mutex<Vec<(String, &'static str, &'static str)>> = Mutex::new(Vec::new());
/// (true: it is another one than before)
pub fn set_in_use(folder: &str, group: &'static str, id: Option<&'static str>) -> bool {
    let mut l = IN_USE.lock().unwrap(); let was = l.iter().position(|x| x.0 == folder && x.1 == group);
    let old = was.map(|i| l.remove(i).2); if let Some(id) = id { if l.len() >= 500 { l.remove(0); } l.push((folder.to_string(), group, id)); } old != id
}
pub fn in_use(folder: &str, group: &str) -> Option<&'static str> { IN_USE.lock().unwrap().iter().find(|x| x.0 == folder && x.1 == group).map(|x| x.2) }
/// The same for a file: the nearest folder above it that has one.
pub fn used_at(path: &str, group: &str) -> Option<&'static str> {
    IN_USE.lock().unwrap().iter().filter(|x| x.1 == group && path.strip_prefix(x.0.trim_end_matches('/')).is_some_and(|r| r.starts_with('/'))).max_by_key(|x| x.0.len()).map(|x| x.2)
}
/// The group of an older name for it (`tsx`, `js` are the TypeScript server's).
pub fn group_of_lang(lang: &str) -> &str { match lang { "tsx" | "js" | "jsx" => "ts", g => g } }

/// A file's language for its server: (the language id servers know, the group), by its name.
pub fn lang_of(path: &str) -> Option<(&'static str, &'static str)> {
    let n = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    // (0.18.2) PHPantom reads Blade itself; next to another PHP engine the Laravel helper does
    if n.ends_with(".blade.php") { return Some(("blade", if used_at(path, "php").is_some_and(|i| i != "phpantom") { "laravel" } else { "php" })) }
    let ext = n.rsplit_once('.').map(|x| x.1).unwrap_or("");
    Some(match ext {
        "php" | "phtml" => ("php", "php"),
        "ts" | "mts" | "cts" => ("typescript", "ts"), "tsx" => ("typescriptreact", "ts"), "js" | "mjs" | "cjs" => ("javascript", "ts"), "jsx" => ("javascriptreact", "ts"),
        "vue" => ("vue", "vue"), "svelte" => ("svelte", "svelte"), "py" | "pyi" => ("python", "py"), "rs" => ("rust", "rs"), "go" => ("go", "go"),
        "java" => ("java", "java"), "kt" | "kts" => ("kotlin", "kt"),
        "c" | "h" => ("c", "c"), "cpp" | "cc" | "cxx" | "c++" | "hpp" | "hh" | "hxx" => ("cpp", "c"), "m" => ("objective-c", "c"), "mm" => ("objective-cpp", "c"),
        "css" => ("css", "css"), "scss" => ("scss", "css"), "less" => ("less", "css"), "html" | "htm" => ("html", "html"),
        "json" => ("json", "json"), "jsonc" => ("jsonc", "json"), "yml" | "yaml" => ("yaml", "yaml"), "sh" | "bash" | "zsh" => ("shellscript", "sh"),
        _ => return None,
    })
}
/// Servers a project's file gets in addition to its own: ty next to Pyrefly and Ruff where the project uses it for Python, the
/// Laravel helper for PHP files when `artisan` is there and the PHP engine does not know Laravel itself (once that is known).
pub fn extra_groups(root: &str, path: &str) -> Vec<&'static str> {
    if path.ends_with(".py") || path.ends_with(".pyi") {
        let mut v = vec![]; if in_use(root, "py") == Some("pyrefly") && in_use(root, "ty").is_some() { v.push("ty"); }
        if uses_ruff(Path::new(root)) || user_on("ruff") { v.push("ruff"); } return v
    }
    let apart = path.ends_with(".php") && !path.ends_with(".blade.php") && in_use(root, "php").is_some_and(|i| i != "phpantom");
    if apart && Path::new(root).join("artisan").is_file() { vec!["laravel"] } else { vec![] }
}
/// The same as it is here now (another device asks this machine, once and after a tool changed). Waits.
pub fn extra_groups_here(root: &str, path: &str) -> Vec<&'static str> {
    if let Some(g) = lang_of(path).map(|l| l.1).filter(|g| has_choice(g)) { if let Ok(s) = find(g, root, "") { found_engine(root, g, &s.bin, || find("ty", root, "").is_ok()); } }
    extra_groups(root, path)
}
/// An engine was found for a folder: kept, with whether ty is there to work next to it. (true: another one than before)
pub fn found_engine(folder: &str, group: &str, bin: &Path, ty: impl FnOnce() -> bool) -> bool {
    let Some(r) = product_of(group, bin).filter(|r| has_choice(r.group)) else { return false };
    let beside = r.id == "pyrefly" && set_in_use(folder, "ty", ty().then_some("ty"));
    set_in_use(folder, r.group, Some(r.id)) || beside
}
/// (0.9.1) Whether a Python project gets Ruff next to its type checker by itself: it configures Ruff (pyproject's
/// [tool.ruff], ruff.toml, .ruff.toml). Any other project only when the user turned Ruff on (Settings → Language
/// servers, `user_on`): it was started (and set up with pip) for every Python project without a formatter's config.
pub fn uses_ruff(root: &Path) -> bool {
    let py = std::fs::read_to_string(root.join("pyproject.toml")).unwrap_or_default();
    py.contains("[tool.ruff") || root.join("ruff.toml").is_file() || root.join(".ruff.toml").is_file()
}
/// Helpers that run only where a project asks for them (Ruff) and that the user turned on for every project
/// (Settings → Languages & Tools: the window says so with `set_user_on`).
/// (tests: each test thread its own, as tests run side by side)
#[cfg(not(test))] static USER_ON: Mutex<Vec<String>> = Mutex::new(Vec::new());
#[cfg(test)] thread_local! { static USER_ON: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) }; }
pub fn set_user_on(groups: &[String]) {
    #[cfg(not(test))] { *USER_ON.lock().unwrap() = groups.to_vec(); }
    #[cfg(test)] USER_ON.with(|u| *u.borrow_mut() = groups.to_vec());
}
pub fn user_on(group: &str) -> bool {
    #[cfg(not(test))] { USER_ON.lock().unwrap().iter().any(|g| g == group) }
    #[cfg(test)] { USER_ON.with(|u| u.borrow().iter().any(|g| g == group)) }
}
/// A helper off unless the project asks for it (Ruff without its config): Settings shows it Off for this project.
pub fn off_by_default(group: &str, root: &Path) -> bool { group == "ruff" && !uses_ruff(root) }

// ---------------------------------------------------------------------------------------------------- places
pub fn home() -> String { std::env::var("HOME").unwrap_or_default() }
/// Tern's folder for servers (tests: their own, through TERN_SERVERS_DIR).
pub fn servers_dir() -> PathBuf {
    if let Ok(d) = std::env::var("TERN_SERVERS_DIR") { return d.into() }
    // (tests set up and remove helpers: never the person's)
    if cfg!(test) { return std::env::temp_dir().join(format!("tern-test-servers-{}", std::process::id())) }
    PathBuf::from(home()).join(".tern/servers")
}
/// The login shell's PATH, read once (an app started from the Dock or a service has a bare one: node from nvm, brew,
/// asdf would not be found), with Tern's usual places in front.
static LOGIN_PATH: OnceLock<String> = OnceLock::new();
/// The login shell's PATH when it was read already (never starts the shell: for the window's thread).
pub fn login_path_if_known() -> Option<String> { LOGIN_PATH.get().cloned() }
pub fn login_path() -> String {
    LOGIN_PATH.get_or_init(|| {
        let full = crate::backend::extras::full_path();
        if cfg!(test) || std::env::var("TERN_NO_ENGINE").is_ok() { return full }
        let raw = Command::new(super::fsx::login_shell()).args(["-lc", "printf '\\n__TERN_PATH__%s\\n' \"$PATH\""]).stdin(Stdio::null()).stderr(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        let shell = raw.lines().find_map(|l| l.strip_prefix("__TERN_PATH__")).unwrap_or("").to_string();
        if shell.is_empty() { return full }
        let mut seen = std::collections::HashSet::new();
        full.split(':').chain(shell.split(':')).filter(|d| !d.is_empty() && seen.insert(d.to_string())).collect::<Vec<_>>().join(":")
    }).clone()
}
pub(in crate::core) fn on_path(path_env: &str, bin: &str) -> Option<PathBuf> { path_env.split(':').map(|d| Path::new(d).join(bin)).find(|p| p.is_file()) }
/// Where Tern's own install of a recipe puts each of its programs: the package managers' folders, and for a download
/// its folder `<dir>/<group>/` with the program where the release file has it (clangd: `clangd_<ver>/bin/clangd`).
pub(in crate::core) fn tern_bins(r: &Recipe, dir: &Path) -> Vec<PathBuf> {
    let mut v = vec![];
    for (b, _) in r.bins {
        v.push(dir.join("node_modules/.bin").join(b));
        v.push(dir.join("py").join(r.group).join("bin").join(b));
        v.push(dir.join("go/bin").join(b));
        v.push(dir.join("composer/vendor/bin").join(b));
        v.push(dir.join(own_folder(r)).join(b));
    }
    for a in assets_of(r) { v.push(dir.join(own_folder(r)).join(a.bin)); }
    v
}
/// A download's folder in Tern's: its group's name, and the engine's own where a language has several (servers/py holds the ones pip
/// set up: never replaced).
pub fn own_folder(r: &Recipe) -> &'static str { if has_choice(r.group) { r.id } else { r.group } }
fn assets_of(r: &Recipe) -> &'static [Asset] { match r.install { Install::Download(a) | Install::Rustup(_, a) => a, _ => &[] } }
/// The file a download's folder gets last, once everything in it is there: without it the folder is not an install
/// (a cancelled or broken one), and Install sets it up again.
pub const COMPLETE: &str = ".tern-complete";
/// Whether a program found in Tern's folder may be used: one of a download's folder only when that install completed.
fn usable(r: &Recipe, dir: &Path, p: &Path) -> bool {
    if assets_of(r).is_empty() { return true }
    let own = dir.join(own_folder(r));
    !p.starts_with(&own) || own.join(COMPLETE).is_file()
}
/// The program of Tern's own copy of a recipe, when it is set up completely.
pub fn tern_copy(r: &Recipe, dir: &Path) -> Option<PathBuf> { tern_bins(r, dir).into_iter().find(|p| p.is_file() && usable(r, dir, p)) }

/// What starts a server: the program, its arguments, its initialization options, its settings (answers to
/// `workspace/configuration`), and its environment.
#[derive(Clone, Debug, Default)]
pub struct Start { pub bin: PathBuf, pub args: Vec<String>, pub init: Option<Value>, pub settings: Value, pub env: Vec<(String, String)>,
    /// (0.9.1) why another copy was passed over ("the Intelephense on PATH is 1.8, older than 1.10: Tern uses its own")
    pub note: Option<String>,
    /// (0.9.1) the runtime it was started with: (Settings → Runtimes' kind, the project's choice then)
    pub rt: Option<(String, Option<String>)> }

/// (0.9.1) Helpers whose version is checked when one is found outside Tern's folder (the project's own, PATH, the developer tools'): the program, how it tells its version, the oldest that works, and the first that does not work with what Tern
/// gives it. Vue's 3.x needs TypeScript's plugin and a client that passes its messages on ("hybrid mode"); Tern runs
/// 2.2 in its own mode. One whose version cannot be read is used as it is.
pub const VERSIONS: &[(&str, &[&str], (u32, u32), Option<(u32, u32)>)] = &[
    ("intelephense", &["--version"], (1, 10), None),
    ("vtsls", &["--version"], (0, 2), None),
    ("typescript-language-server", &["--version"], (4, 0), None),
    ("vue-language-server", &["--version"], (2, 0), Some((3, 0))),
    ("gopls", &["version"], (0, 12), None),
    ("phpantom_lsp", &["--version"], (1, 0), None),
    ("pyrefly", &["--version"], (1, 0), None),
    ("ty", &["--version"], (1, 0), None),
    // (`ruff server` is stable since 0.5.3)
    ("ruff", &["--version"], (0, 5), None),
    ("clangd", &["--version"], (15, 0), None),
    ("bash-language-server", &["--version"], (5, 0), None),
];
/// The first `x.y` of a program's version output (helpers: no Java rule).
fn xy(s: &str) -> Option<(u32, u32)> {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let c = RE.get_or_init(|| regex::Regex::new(r"(\d+)\.(\d+)").unwrap()).captures(s)?;
    Some((c[1].parse().ok()?, c[2].parse().ok()?))
}
/// Whether a helper's version is one Tern can use: Err with why not ("1.8, older than 1.10"). Its version is read
/// off the window's thread (finding a server always is), at most 3 seconds, remembered by the program and its
/// change time (runtimes::version_of).
pub fn version_fits(bin: &Path, out: Option<&str>) -> Result<(), String> {
    let name = bin.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let Some((_, args, min, below)) = VERSIONS.iter().find(|v| v.0 == name) else { return Ok(()) };
    let v = match out { Some(o) => xy(o), None => super::runtimes::version_of(bin, args).as_deref().and_then(xy) };
    let Some(v) = v else { return Ok(()) };
    if v < *min { return Err(format!("{}.{}, older than {}.{}", v.0, v.1, min.0, min.1)) }
    if let Some(b) = below { if v >= *b { return Err(format!("{}.{}; Tern uses version {} of it", v.0, v.1, min.0)) } }
    Ok(())
}

/// The server of a group for a project, if one is here: Tern's own copy first (what Tern set up), then the
/// project's (node_modules/.bin, vendor/bin), then PATH (an adequate one already installed is used as it is).
/// Err: `not-installed:<label>`, or what is wrong in plain words.
pub fn find(group: &str, root: &str, java_home: &str) -> Result<Start, String> { find_in(group, root, java_home, &servers_dir()) }
pub fn find_in(group: &str, root: &str, java_home: &str, dir: &Path) -> Result<Start, String> { find_with(group, root, java_home, dir, &login_path()) }
#[cfg(test)] thread_local! { /** how often this thread looked for a server (tests) */ pub static LOOKED: std::cell::Cell<i64> = const { std::cell::Cell::new(0) }; }
/// The same with this PATH to look on (tests: their own). (0.9.1) With the runtime it uses, as the project's choice
/// stood (Settings → Runtimes): when that choice changes, the window offers to restart it.
pub fn find_with(group: &str, root: &str, java_home: &str, dir: &Path, base_path: &str) -> Result<Start, String> {
    find_under(group, root, root, java_home, dir, base_path)
}
/// (0.18.2) The same for an engine that works in a folder of the project (core/lsp_project.rs): its packages and its environment
/// are that folder's, else those of a folder above it, up to the project's own.
pub fn find_under(group: &str, top: &str, folder: &str, java_home: &str, dir: &Path, base_path: &str) -> Result<Start, String> {
    #[cfg(test)] LOOKED.with(|c| c.set(c.get() + 1));
    find_inner(group, top, folder, java_home, dir, base_path).map(|mut s| { s.rt = product_of(group_of_lang(group), &s.bin).and_then(runtime_of).and_then(|k| runtime_now(folder, k)); s })
}
/// A folder and those above it, up to the project's.
fn up_to<'a>(top: &'a str, folder: &'a str) -> impl Iterator<Item = &'a Path> { let top = Path::new(top); Path::new(folder).ancestors().take_while(move |p| p.starts_with(top)) }
/// The runtime a group's helper depends on (Settings → Runtimes' kind): jdtls and Kotlin LSP a JDK, the npm-based
/// ones Node, basedpyright the Python virtualenv, Laravel LSP PHP, gopls Go, rust-analyzer Rust.
fn runtime_of(r: &'static Recipe) -> Option<&'static str> {
    Some(match r.group { "java" | "kt" => "jdk", "py" | "ty" => "python", "laravel" => "php", "go" => "go", "rs" => "rust", _ if matches!(r.install, Install::Npm(_)) => "node", _ => return None })
}
fn runtime_now(root: &str, k: &str) -> Option<(String, Option<String>)> { Some((k.to_string(), super::runtimes::chosen(root).get(k).cloned())) }
/// That runtime as the project's choice stands now here: (kind, the chosen path; None = found automatically).
pub fn runtime_choice(root: &str, group: &str) -> Option<(String, Option<String>)> {
    let g = group_of_lang(group); runtime_now(root, runtime_of(in_use(root, g).and_then(recipe_id).or_else(|| engine_here(g))?)?)
}
/// "JDK 21", "Node 20", "Python 3.12"; "the JDK found automatically" (its version read here, remembered).
pub fn runtime_label(kind: &str, value: Option<&str>) -> String {
    let name = super::runtimes::name_of(kind);
    let Some(path) = value else { return format!("the {name} found automatically") };
    let (prog, args): (&str, &[&str]) = match kind { "jdk" => ("java", &["-version"]), "go" => ("go", &["version"]), "rust" => ("rustc", &["--version"]), "python" => ("python3", &["--version"]), k => (k, &["--version"]) };
    let p = Path::new(path);
    let bin = if p.is_file() { p.to_path_buf() } else { super::runtimes::bin_dir(kind, path).map(|d| d.join(prog)).filter(|b| b.is_file()).unwrap_or_else(|| p.join("bin/python")) };
    match super::runtimes::version_of(&bin, args) {
        Some(v) => { let mut it = v.split('.'); let a = it.next().unwrap_or(""); let b = it.next().unwrap_or("0"); if matches!(kind, "jdk" | "node") { format!("{name} {a}") } else { format!("{name} {a}.{b}") } }
        None => format!("{name} at {path}"),
    }
}
const OFF_HERE: &str = "not-needed: turned off in this project";
fn find_inner(group: &str, top: &str, root: &str, java_home: &str, dir: &Path, base_path: &str) -> Result<Start, String> {
    let group = group_of_lang(group);
    let suggested = recipe(group).ok_or_else(|| format!("no language server for {group}"))?;
    if group == "laravel" && !Path::new(root).join("artisan").is_file() { return Err("not-needed: not a Laravel project".into()) }
    // (0.8.5) the project's chosen runtimes (core/runtimes.rs, kept on this machine): their programs first on PATH
    // (Node for the npm-based helpers), its JDK for jdtls, its virtualenv for basedpyright
    let chosen = super::runtimes::chosen(root);
    let dir = dir.to_path_buf(); let path_env = super::runtimes::path_with(root, base_path);
    if group == "java" { if installs::is_off(suggested.id, top) { return Err(OFF_HERE.into()) } return jdtls(root, &dir, chosen.get("jdk").map(String::as_str).unwrap_or(java_home)) }
    // (0.18.2) the engine the person chose; without a choice one that is here already (an older Tern set it up, or it is theirs) goes on
    // being used, before the suggested one: nothing is switched by itself
    let list: Vec<&'static Recipe> = match chosen_engine(group) { Some(r) => vec![r], None => RECIPES.iter().rev().filter(|r| r.group == group).collect() };
    let mut passed: Vec<String> = vec![];
    let last = list.last().copied().unwrap_or(suggested);
    let Some((r, bin, args)) = list.into_iter().find_map(|r| program_of(r, top, root, &dir, &path_env, &mut passed).map(|(b, a)| (r, b, a))) else {
        if installs::is_off(last.id, top) { return Err(OFF_HERE.into()) }
        return Err(format!("not-installed:{}{}", last.label, passed.first().map(|p| format!(" — Tern uses its own {}: {p}", last.label)).unwrap_or_default()))
    };
    if installs::is_off(r.id, top) { return Err(OFF_HERE.into()) }
    let note = passed.first().map(|p| format!("Tern uses its own {}: {p}", r.label));
    let name = bin.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut s = Start { bin, args: args.iter().map(|a| a.to_string()).collect(), note, ..Default::default() };
    s.env.push(("PATH".into(), path_env));
    match group {
        // the TypeScript server Tern installed, for a project without its own
        "ts" if name == "typescript-language-server" && !Path::new(root).join("node_modules/typescript/lib/tsserver.js").is_file() => {
            let p = dir.join("node_modules/typescript/lib/tsserver.js");
            if p.is_file() { s.init = Some(json!({"tsserver": {"path": p.to_string_lossy()}})); }
        }
        // the project's virtualenv: imports resolve into its packages
        "py" | "ty" => {
            let picked = chosen.get("python").map(PathBuf::from).and_then(|v| if v.is_dir() { ["bin/python", "bin/python3"].iter().map(|b| v.join(b)).find(|p| p.exists()).map(|i| PyEnv { interpreter: i, venv: v.clone() }) } else { v.parent().and_then(|b| b.parent()).map(|venv| PyEnv { interpreter: v.clone(), venv: venv.to_path_buf() }) });
            let env = picked.or_else(|| up_to(top, root).find_map(|d| python_env(d, &home())));
            // (0.18.2) Django's types, when Tern has them and the project has none of its own
            let types = if uses_django(top, root) { django_types(&dir, env.as_ref()) } else { None };
            match r.id {
                "pyrefly" => {
                    let mut py = json!({"analysis": {"diagnosticMode": "openFilesOnly", "completeFunctionParens": true}});
                    if let Some(e) = &env { py["pythonPath"] = json!(e.interpreter.to_string_lossy()); }
                    if let Some(t) = types { py["pyrefly"] = json!({"extraSearchPaths": [t]}); }
                    s.settings = json!({"python": py.clone()}); s.init = Some(py); return Ok(s)
                }
                // (the problems are Pyrefly's: two checkers would say each twice)
                "ty" => {
                    let mut c = json!({}); if let Some(e) = &env { c["python"] = json!(e.venv.to_string_lossy()); } if let Some(t) = types { c["extra-paths"] = json!([t]); }
                    // (a project's own list of folders to check, `[tool.ty.src] include`, would hide the usages in all the others)
                    let i = json!({"diagnosticMode": "off", "configuration": {"environment": c, "src": {"include": ["**"]}}}); s.settings = json!({"ty": i.clone()}); s.init = Some(i); return Ok(s)
                }
                _ => {}
            }
            // only open files are checked (memory), as strictly as most projects expect (basedpyright's own level gave 1,026 warnings in
            // 5 files of a project that sets none; a project's own setting wins)
            let mut py = json!({"analysis": {"diagnosticMode": "openFilesOnly", "autoSearchPaths": true, "typeCheckingMode": "standard"}});
            if let Some(env) = env { py["pythonPath"] = json!(env.interpreter.to_string_lossy()); if let (Some(p), Some(n)) = (env.venv.parent(), env.venv.file_name()) { py["venvPath"] = json!(p.to_string_lossy()); py["venv"] = json!(n.to_string_lossy()); } }
            s.settings = json!({"python": py.clone(), "basedpyright": {"analysis": py["analysis"].clone()}});
        }
        "php" if r.id == "intelephense" => { s.init = Some(json!({"storagePath": dir.join("intelephense").to_string_lossy(), "clearCache": false})); s.settings = json!({"intelephense": {"files": {"maxSize": 5_000_000}}}); }
        // (0.9.1) inlay hints: the parameter names of literal arguments (off in these servers
        // unless asked for; Settings → Editor "Inlay hints" turns them off in the editor)
        "ts" | "vue" => {
            let hints = json!({"parameterNames": {"enabled": "literals"}, "enumMemberValues": {"enabled": true}});
            // (a move is asked about before it is done, `Hub::will_rename`: no second time after it)
            // (one program that knows the project: the second, quick one answers from a single file while it is read: "(loading...) any", an import instead of the place)
            let one = json!({"inlayHints": hints, "updateImportsOnFileMove": {"enabled": "never"}, "suggest": {"completeFunctionCalls": true}, "tsserver": {"useSyntaxServer": "never"}});
            let mut one = one;
            if r.group == "vue" {
                one["suggest"] = json!({}); // (it would say them only when asked about one row: `suggest::with_brackets`)
                let own = Path::new(root).join("node_modules/typescript/lib"); let tsdk = if own.is_dir() { own } else { dir.join("node_modules/typescript/lib") };
                s.init = Some(json!({"typescript": {"tsdk": tsdk.to_string_lossy()}, "vue": {"hybridMode": false}}));
            }
            s.settings = json!({"typescript": one.clone(), "javascript": one, "completions": {"completeFunctionCalls": true}});
            if name == "typescript-language-server" { let prefs = json!({"preferences": {"includeInlayParameterNameHints": "literals", "includeInlayEnumMemberValueHints": true}}); match s.init.as_mut() { Some(i) => { for (k, v) in prefs.as_object().into_iter().flatten() { i[k] = v.clone(); } } None => s.init = Some(prefs) } }
        }
        // Kotlin LSP brings its own Java; Gradle and Maven projects import with the project's JDK
        "kt" => { if let Some(j) = chosen.get("jdk").map(String::as_str).or(Some(java_home)).filter(|j| !j.is_empty() && Path::new(j).join("bin/java").is_file()) { s.env.push(("JAVA_HOME".into(), j.to_string())); } }
        _ => {}
    }
    Ok(s)
}
/// The program of one engine: Tern's own copy, the project's, then PATH's (one outside Tern's folder only when its version fits;
/// `passed`: the ones that do not, and why).
fn program_of(r: &'static Recipe, top: &str, root: &str, dir: &Path, path_env: &str, passed: &mut Vec<String>) -> Option<(PathBuf, &'static [&'static str])> {
    let group = r.group;
    let mut cands: Vec<(PathBuf, &'static [&'static str])> = vec![];
    for (b, args) in r.bins {
        for p in [dir.join("node_modules/.bin").join(b), dir.join("py").join(r.group).join("bin").join(b), dir.join("go/bin").join(b), dir.join("composer/vendor/bin").join(b), dir.join(own_folder(r)).join(b)] { cands.push((p, args)); }
        for d in up_to(top, root) { cands.push((d.join("node_modules/.bin").join(b), args)); cands.push((d.join("vendor/bin").join(b), args)); }
    }
    // (0.9.1) Ruff of the project's virtualenv before Tern's (the version the project's config is written for)
    // (0.18.2) and its Pyrefly or ty, for the same reason
    if matches!(r.id, "ruff" | "pyrefly" | "ty") { if let Some(e) = up_to(top, root).find_map(|d| python_env(d, &home())) { cands.insert(0, (e.venv.join("bin").join(r.id), r.bins[0].1)); } }
    // rust-analyzer of the user's toolchain; a download's program where its release unpacks (clangd, Kotlin LSP)
    if group == "rs" && let Some(p) = super::still::rust_analyzer(Path::new(root)) { cands.push((p, &[])); }
    let first_args: &'static [&'static str] = r.bins.first().map(|b| b.1).unwrap_or(&[]);
    for a in assets_of(r) { cands.push((dir.join(own_folder(r)).join(a.bin), first_args)); }
    let own = cands.len();
    for (b, args) in r.bins { if let Some(p) = on_path(path_env, b) { cands.push((p, args)); } }
    // Xcode's or the Command Line Tools' clangd (looked at directly: `xcrun` would offer to install the tools)
    if group == "c" && cfg!(target_os = "macos") { for p in ["/Library/Developer/CommandLineTools/usr/bin/clangd", "/Applications/Xcode.app/Contents/Developer/Toolchains/XcodeDefault.xctoolchain/usr/bin/clangd"] { cands.push((PathBuf::from(p), &[])); } }
    // (a download's folder counts only once its install completed: a cancelled one is set up again)
    // (0.9.1) one outside Tern's folder (the project's, PATH's, Xcode's) only when its version fits; else Tern sets up
    // its own, and says why
    let ours = |c: &Path| c.starts_with(dir);
    cands.into_iter().enumerate().find(|(i, (c, _))| {
        if !c.is_file() || !usable(r, dir, c) || (*i >= own && mac_stub(c)) { return false }
        if ours(c) { return true }
        match version_fits(c, None) { Ok(()) => true, Err(why) => { passed.push(format!("the {} at {} is {why}", r.label, c.display())); false } }
    }).map(|x| x.1)
}
/// Eclipse JDT LS: Java (the project's JDK, Settings → Editor, else one found here) running its launcher.
fn jdtls(root: &str, dir: &Path, java_home: &str) -> Result<Start, String> {
    let r = recipe("java").unwrap();
    let home_dir = dir.join("java");
    let launcher = std::fs::read_dir(home_dir.join("plugins")).ok().filter(|_| home_dir.join(COMPLETE).is_file()).and_then(|rd| rd.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| { let n = n.to_string_lossy(); n.starts_with("org.eclipse.equinox.launcher_") && n.ends_with(".jar") })));
    let Some(launcher) = launcher else {
        // one on PATH (brew install jdtls) runs as it is
        if let Some(p) = on_path(&login_path(), "jdtls") { return Ok(Start { bin: p, args: vec!["-data".into(), data_dir(dir, root)], env: vec![("PATH".into(), login_path())], ..Default::default() }) }
        return Err(format!("not-installed:{}", r.label))
    };
    let jdk = java_for(java_home).map_err(|e| e)?;
    let config = match (cfg!(target_os = "macos"), cfg!(target_arch = "aarch64")) { (true, true) => "config_mac_arm", (true, false) => "config_mac", (false, true) => "config_linux_arm", _ => "config_linux" };
    let config = if home_dir.join(config).is_dir() { config } else if cfg!(target_os = "macos") { "config_mac" } else { "config_linux" };
    let args = ["-Declipse.application=org.eclipse.jdt.ls.core.id1", "-Dosgi.bundles.defaultStartLevel=4", "-Declipse.product=org.eclipse.jdt.ls.core.product", "-Xmx1G", "--add-modules=ALL-SYSTEM", "--add-opens", "java.base/java.util=ALL-UNNAMED", "--add-opens", "java.base/java.lang=ALL-UNNAMED", "-jar"]
        .iter().map(|s| s.to_string()).chain([launcher.to_string_lossy().to_string(), "-configuration".into(), home_dir.join(config).to_string_lossy().to_string(), "-data".into(), data_dir(dir, root)]).collect();
    // (0.9.1) Microsoft's java-debug, once Tern set it up on this machine: jdtls loads it and starts the debugger of a Java debug session (core/dap_adapters.rs)
    let init = crate::core::dap_adapters::java_debug_jar().map(|j| json!({"bundles": [j.to_string_lossy()]}));
    Ok(Start { bin: jdk.join("bin/java"), args, init, env: vec![("JAVA_HOME".into(), jdk.to_string_lossy().to_string()), ("PATH".into(), login_path())], ..Default::default() })
}
/// jdtls's workspace folder for a project (in Tern's folder, one per project).
fn data_dir(dir: &Path, root: &str) -> String { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); root.hash(&mut h); dir.join("java-data").join(format!("{:x}", h.finish())).to_string_lossy().to_string() }
/// A JDK new enough for jdtls: the project's (or Settings') when set, else one found here.
pub fn java_for(java_home: &str) -> Result<PathBuf, String> {
    let mac = if cfg!(target_os = "macos") { Command::new("/usr/libexec/java_home").args(["-v", "21+"]).stderr(Stdio::null()).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| !s.is_empty()) } else { None };
    let jdk = if !java_home.is_empty() { Some(PathBuf::from(java_home)) } else { crate::core::files::run::detect_java(&home(), &[PathBuf::from("/Applications")], std::env::var("JAVA_HOME").ok(), mac) };
    let need = |found: Option<(u32, u32)>| format!("{} {} or newer is needed for {}{} — Install a JDK ({}) or set its folder in Settings → Editor", JAVA.name, JAVA.min.0, recipe("java").map(|r| r.label).unwrap_or("jdtls"), found.map(|v| format!(" (this one is {})", v.0)).unwrap_or_default(), JAVA.url);
    let Some(jdk) = jdk.filter(|j| j.join("bin/java").is_file()) else { return Err(need(None)) };
    match version_of(&jdk.join("bin/java").to_string_lossy(), &["-version"], &login_path()) { Some(v) if v >= JAVA.min => Ok(jdk), Some(v) => Err(need(Some(v))), None => Ok(jdk) }
}

// ---------------------------------------------------------------------------------------------------- runtimes
/// The first `x.y` in a program's version output (stdout or stderr: `java -version` writes to stderr).
pub fn parse_version(s: &str) -> Option<(u32, u32)> {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"(\d+)\.(\d+)").unwrap());
    // `java -version`: "openjdk version \"21.0.2\""; older Java: "1.8.0" is 8
    re.captures(s).map(|c| { let (a, b) = (c[1].parse().unwrap_or(0), c[2].parse().unwrap_or(0)); if a == 1 && s.contains("java") || a == 1 && s.contains("jdk") { (b, 0) } else { (a, b) } })
}
fn version_of(cmd: &str, args: &[&str], path_env: &str) -> Option<(u32, u32)> {
    let o = super::still::still(Command::new(cmd).args(args).env("PATH", path_env).stdin(Stdio::null())).output().ok()?;
    parse_version(&format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}
/// Whether a runtime is here and new enough; Err: what to do, in plain words.
/// macOS's stand-ins in /usr/bin (python3, java) that, run without the developer tools or a JDK, open a dialog
/// offering to install them: treated as missing, never run.
fn mac_stub(bin: &Path) -> bool {
    if !cfg!(target_os = "macos") { return false }
    match bin.to_str() {
        Some("/usr/bin/python3") => !Path::new("/Library/Developer/CommandLineTools/usr/bin/python3").exists() && !Path::new("/Applications/Xcode.app").exists(),
        Some("/usr/bin/java") => !Command::new("/usr/libexec/java_home").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()),
        // (0.9.1: its version is asked now) clangd's stand-in without the developer tools
        Some("/usr/bin/clangd") => !Path::new("/Library/Developer/CommandLineTools/usr/bin/clangd").exists() && !Path::new("/Applications/Xcode.app/Contents/Developer/Toolchains/XcodeDefault.xctoolchain/usr/bin/clangd").exists(),
        _ => false,
    }
}
pub fn runtime_ok(rt: &Runtime, for_label: &str, path_env: &str) -> Result<(), String> {
    let args: &[&str] = if rt.cmd == "go" { &["version"] } else if rt.cmd == "java" { &["-version"] } else { &["--version"] };
    let bin = on_path(path_env, rt.cmd).filter(|p| !mac_stub(p)).map(|p| p.to_string_lossy().to_string());
    let v = bin.as_deref().and_then(|b| version_of(b, args, path_env));
    match v {
        Some(v) if v >= rt.min => Ok(()),
        found => Err(format!("{} {}{} or newer is needed for {}{} — Install {} ({})", rt.name, rt.min.0, if rt.min.1 > 0 || rt.name == "Python" { format!(".{}", rt.min.1) } else { String::new() }, for_label,
            found.map(|v| format!(" (this machine has {}.{})", v.0, v.1)).unwrap_or_default(), rt.name, rt.url)),
    }
}

// ---------------------------------------------------------------------------------------------------- Python
/// A project's Python environment: its interpreter and its folder.
#[derive(Clone, Debug, PartialEq)]
pub struct PyEnv { pub interpreter: PathBuf, pub venv: PathBuf }
/// The project's virtualenv, where it usually is: `.venv` (uv, poetry in-project, `python -m venv`),
/// `venv`, `env`, then Poetry's own folder for the project (pyproject's name).
pub fn python_env(root: &Path, home: &str) -> Option<PyEnv> {
    // (0.9.1) a link whose interpreter is gone (Python upgraded or removed) is not an environment
    let interp = |v: &Path| ["bin/python", "bin/python3", "Scripts/python.exe"].iter().map(|b| v.join(b)).find(|p| p.is_file());
    for name in [".venv", "venv", "env", ".env"] {
        let v = root.join(name);
        if v.join("pyvenv.cfg").is_file() || (name != ".env" && v.join("bin").is_dir()) { if let Some(i) = interp(&v) { return Some(PyEnv { interpreter: i, venv: v }) } }
    }
    // Poetry keeps it in its cache: <name>-<hash>-py<version>
    let py = std::fs::read_to_string(root.join("pyproject.toml")).ok()?;
    let doc: toml::Value = toml::from_str(&py).ok()?;
    let name = doc.get("tool").and_then(|t| t.get("poetry")).and_then(|p| p.get("name")).or_else(|| doc.get("project").and_then(|p| p.get("name"))).and_then(|n| n.as_str())?;
    if doc.get("tool").and_then(|t| t.get("poetry")).is_none() { return None }
    let norm: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    for cache in [Path::new(home).join("Library/Caches/pypoetry/virtualenvs"), Path::new(home).join(".cache/pypoetry/virtualenvs")] {
        let Ok(rd) = std::fs::read_dir(&cache) else { continue };
        let mut found: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&format!("{norm}-")))).collect();
        found.sort();
        if let Some(v) = found.pop() { if let Some(i) = interp(&v) { return Some(PyEnv { interpreter: i, venv: v }) } }
    }
    None
}

/// (0.9.1) Whether a virtualenv's interpreter can run: what it links to is there and runnable (no process is
/// started); remembered for a few seconds (a terminal opening, a task, a status check ask it often).
pub fn python_runs(interp: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    static CACHE: Mutex<Option<HashMap<PathBuf, (std::time::Instant, bool)>>> = Mutex::new(None);
    if let Some((at, ok)) = CACHE.lock().unwrap().get_or_insert_with(HashMap::new).get(interp) { if at.elapsed() < std::time::Duration::from_secs(10) { return *ok } }
    let ok = std::fs::metadata(interp).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(interp.to_path_buf(), (std::time::Instant::now(), ok));
    ok
}
/// A project's virtualenv folder whose interpreter cannot run (a link to a Python that is gone): (its folder, why).
pub fn broken_venv(root: &Path) -> Option<(PathBuf, String)> {
    for name in [".venv", "venv", "env"] {
        let v = root.join(name);
        if !v.join("pyvenv.cfg").is_file() { continue }
        let Some(i) = ["bin/python", "bin/python3"].iter().map(|b| v.join(b)).find(|p| p.is_symlink() || p.exists()) else { continue };
        if python_runs(&i) { return None }
        let to = std::fs::read_link(&i).map(|t| format!(" (it links to {}, which is not there)", t.display())).unwrap_or_default();
        return Some((v, format!("The project's {name} cannot run: its Python is gone{to}. Terminals and tasks do not use it; make it again (python3 -m venv --clear {name}, or uv venv)")))
    }
    None
}

// ---------------------------------------------------------------------------------------------------- installing
/// An install, as the window shows it: running (with its step), done, or failed (with what to do).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InstallState { pub group: String, pub label: String, pub state: String, pub step: String, #[serde(default)] pub error: Option<String> }
/// Start setting up a group's server here (core/installs.rs: once at a time, only when it may be set up); its
/// steps are read with `install_state`. Each call is one more waiter for `install_cancel`.
pub fn install_start(group: &str, root: &str) -> Result<InstallState, String> {
    let mut l = with_companions(recipe_here(group)?.id).into_iter(); let first = installs::start(l.next().unwrap_or(""), root)?; for i in l { if !installs::ours(i) { installs::start(i, root)?; } } Ok(first)
}
/// (into this folder, with these programs: tests)
pub(crate) fn install_start_in(group: &str, dir: PathBuf, path_env: String) -> Result<InstallState, String> {
    let r = recipe_here(group)?;
    installs::start_with(r.id, Box::new(move |cancel, step| install(r, &dir, &path_env, cancel, step).map(|_| ())))
}
fn recipe_here(group: &str) -> Result<&'static Recipe, String> { let g = group_of_lang(group); engine_here(g).ok_or_else(|| format!("no language server for {g}")) }
pub fn install_state(group: &str) -> InstallState {
    let Ok(r) = recipe_here(group) else { return installs::state(group) }; let all: Vec<InstallState> = with_companions(r.id).into_iter().map(installs::state).collect();
    // (set up together: done when all are, failed when the engine did)
    if all[0].state == "done" { if let Some(s) = all.iter().find(|s| s.state == "running") { return s.clone() } } all.into_iter().next().unwrap()
}
/// (0.9.1) Cancel (the status bar, the helpers' menu, Settings): stopped now, whoever waits for it.
pub fn install_cancel_now(group: &str) { if let Ok(r) = recipe_here(group) { for i in with_companions(r.id) { installs::cancel(i, true); } } }
/// One waiter stops waiting (its project closed): the set-up is cancelled only when no one else waits for it.
pub fn install_cancel(group: &str) { if let Ok(r) = recipe_here(group) { for i in with_companions(r.id) { installs::cancel(i, false); } } }
/// Whether a project has any use for a helper (Laravel LSP: only with artisan, next to a PHP engine that does not know Laravel; ty:
/// next to Pyrefly; Ruff: only where it is configured or turned on).
pub fn wanted_in(r: &Recipe, root: &str) -> bool {
    let engine = |g: &str| find(g, root, "").ok().and_then(|s| product_of(g, &s.bin)).or_else(|| engine_here(g)).map_or("", |r| r.id);
    match r.group { "laravel" => Path::new(root).join("artisan").is_file() && engine("php") != "phpantom", "ty" => engine("py") == "pyrefly", "ruff" => uses_ruff(Path::new(root)) || user_on("ruff"), _ => true }
}
/// (0.18.2) Whether a Python project uses Django: its manage.py, or its list of packages names it.
pub fn uses_django(top: &str, root: &str) -> bool {
    static RE: OnceLock<regex::Regex> = OnceLock::new(); let re = RE.get_or_init(|| regex::Regex::new(r#"(?im)(^|["'\s])django\s*($|["'\[=<>~!;,^])"#).unwrap());
    up_to(top, root).any(|d| d.join("manage.py").is_file() || ["pyproject.toml", "requirements.txt", "setup.cfg", "setup.py", "Pipfile"].iter().any(|f| super::fsx::read_head(&d.join(f), 256 << 10).is_some_and(|t| re.is_match(&t))))
}
/// Django's types of Tern's own, unless the project's environment has them itself.
fn django_types(dir: &Path, env: Option<&PyEnv>) -> Option<String> {
    let d = dir.join("django-stubs"); if !d.join(COMPLETE).is_file() || own_django_types(env) { return None } Some(d.to_string_lossy().into_owned())
}
fn own_django_types(env: Option<&PyEnv>) -> bool { env.is_some_and(|e| std::fs::read_dir(e.venv.join("lib")).into_iter().flatten().flatten().any(|p| p.path().join("site-packages/django-stubs").is_dir())) }
/// Whether Django's types would help this project here and are not on this machine.
pub fn wants_django_types(root: &str) -> bool { uses_django(root, root) && !own_django_types(python_env(Path::new(root), &home()).as_ref()) && !servers_dir().join("django-stubs").join(COMPLETE).is_file() }
/// (0.18.2) Tern's own Go, when it was set up here: its programs' folder.
pub fn go_bin() -> Option<PathBuf> { let d = servers_dir().join("go-sdk"); d.join(COMPLETE).is_file().then(|| d.join("go/bin")) }
/// The first `go` on this PATH that is new enough (a program's version is read once, core/runtimes.rs).
pub fn go_for(rt: &Runtime, label: &str, path_env: &str) -> Result<PathBuf, String> {
    let mut old = None;
    for d in path_env.split(':').filter(|d| !d.is_empty()) { let b = Path::new(d).join(rt.cmd); if !b.is_file() { continue } match super::runtimes::version_of(&b, &["version"]).as_deref().and_then(xy) { Some(v) if v >= rt.min => return Ok(b), v => { old = old.or(v); } } }
    Err(format!("{} {}.{} or newer is needed for {label}{} — Install {} ({})", rt.name, rt.min.0, rt.min.1, old.map(|v| format!(" (this machine has {}.{})", v.0, v.1)).unwrap_or_default(), rt.name, rt.url))
}
/// Whether "Turn off" does something for a tool: a language's helper (`find` reads it), golangci-lint; not what one only reads or runs.
pub fn can_be_off(id: &str) -> bool { id == super::golint::ID || RECIPES.iter().any(|r| r.id == id) }
/// What Tern's copy says its version is (one that can: `VERSIONS`).
pub fn version_of_copy(r: &Recipe, dir: &Path) -> Option<String> { let b = tern_copy(r, dir)?; let n = b.file_name()?.to_string_lossy().to_string(); let v = VERSIONS.iter().find(|v| v.0 == n)?; super::runtimes::version_of(&b, v.1).map(|s| version_in(&s)).filter(|s| !s.is_empty()) }
/// The first version (`x.y.z`, a date) in a release file's address.
pub fn version_in(url: &str) -> String {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"\d+(?:[.-]\d+)+").unwrap()).find(url).map(|m| m.as_str().to_string()).unwrap_or_default()
}
/// The name of an npm package without its version.
fn npm_name(p: &str) -> &str { p.rfind('@').filter(|i| *i > 0).map_or(p, |i| &p[..i]) }
/// Take Tern's copy of a recipe away: only what Tern put there, never the person's own; a package another helper of
/// Tern's still needs stays (CSS, HTML and JSON come in one; TypeScript's is vtsls's and Vue's).
pub fn uninstall(r: &Recipe, dir: &Path, path_env: &str) -> Result<(), String> {
    if !dir.is_dir() { return Ok(()) }
    let no = std::sync::atomic::AtomicBool::new(false); let env = [("PATH", path_env.to_string())];
    let _one = alone_in(r, dir, &no, &|| {})?;
    let bins = |sub: &str| -> Result<(), String> { for (b, _) in r.bins { installs::remove_folder(&dir.join(sub).join(b))?; } Ok(()) };
    match r.install {
        Install::Npm(pkgs) => {
            bins("node_modules/.bin")?;
            let left: Vec<&str> = RECIPES.iter().chain(PARTS).chain(super::files::formatters::RECIPES).filter(|o| o.id != r.id && tern_copy(o, dir).is_some()).filter_map(|o| match o.install { Install::Npm(p) => Some(p), _ => None }).flatten().map(|p| npm_name(p)).collect();
            let gone: Vec<&str> = pkgs.iter().map(|p| npm_name(p)).filter(|p| !left.contains(p)).collect();
            // (npm takes away what came with it too, and forgets it; else the next helper brings it back)
            let list = dir.join("package.json");
            if let Some(npm) = on_path(path_env, "npm").filter(|_| list.is_file() && !gone.is_empty()) { let d = dir.to_string_lossy(); let mut a = vec!["uninstall", "--prefix", &d, "--no-audit", "--no-fund", "--loglevel=error"]; a.extend(&gone); let _ = run(&npm.to_string_lossy(), &a, dir, &env, &no); }
            if let Some(mut v) = std::fs::read(&list).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) { let mut had = false; if let Some(m) = v["dependencies"].as_object_mut() { for p in &gone { had |= m.remove(*p).is_some(); } } if had { std::fs::write(&list, v.to_string()).map_err(|e| format!("{}: {e}", list.display()))?; } }
            for p in gone { installs::remove_folder(&dir.join("node_modules").join(p))?; }
        }
        Install::Pip(_) => installs::remove_folder(&dir.join("py").join(r.group))?,
        Install::Go(_) => bins("go/bin")?,
        Install::Composer(p) => {
            let (p, home) = (p.split(':').next().unwrap_or(p), dir.join("composer"));
            if let Some(c) = on_path(path_env, "composer").filter(|_| home.join("composer.json").is_file()) { let _ = run(&c.to_string_lossy(), &["global", "remove", "--no-interaction", "--no-progress", p], dir, &[env[0].clone(), ("COMPOSER_HOME", home.to_string_lossy().to_string())], &no); }
            bins("composer/vendor/bin")?; installs::remove_folder(&home.join("vendor").join(p))?;
        }
        Install::Rustup(..) | Install::Download(_) => installs::remove_folder(&dir.join(own_folder(r)))?,
    }
    Ok(())
}

/// One set-up at a time per folder of Tern's: every npm-based helper (PHP, TypeScript, Vue, Svelte, CSS, HTML, JSON,
/// YAML, Bash) installs into the same `--prefix`, and two npm runs there at once break each other's node_modules.
fn folder_of(r: &Recipe, dir: &Path) -> PathBuf {
    match r.install { Install::Npm(_) => dir.to_path_buf(), Install::Pip(_) => dir.join("py").join(r.group), Install::Go(_) => dir.join("go"), Install::Composer(_) => dir.join("composer"), _ => dir.join(own_folder(r)) }
}
/// Alone in a recipe's folder until this is dropped: no other set-up there, of this Tern or another one on this machine (a second
/// window, its background engine, a Tern Server). Its file is beside the folder: a download takes the whole folder's place.
fn alone_in(r: &Recipe, dir: &Path, cancel: &std::sync::atomic::AtomicBool, waits: &dyn Fn()) -> Result<std::fs::File, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = folder_of(r, dir).strip_prefix(dir).map(|p| p.to_string_lossy().replace('/', "-")).unwrap_or_default();
    let f = dir.join(if name.is_empty() { ".lock".to_string() } else { format!(".{name}.lock") }); let err = |e: std::io::Error| format!("{}: {e}", f.display());
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&f).map_err(err)?;
    loop {
        match file.try_lock() { Ok(()) => return Ok(file), Err(std::fs::TryLockError::WouldBlock) => {} Err(std::fs::TryLockError::Error(e)) => return Err(err(e)) }
        if cancel.load(std::sync::atomic::Ordering::Relaxed) { return Err("Cancelled".into()) }
        waits(); std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// A command's run, its output kept for the error; stopped when cancelled.
pub(in crate::core) fn run(cmd: &str, args: &[&str], cwd: &Path, env: &[(&str, String)], cancel: &std::sync::atomic::AtomicBool) -> Result<String, String> {
    let mut c = Command::new(cmd); c.args(args).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (k, v) in env { c.env(k, v); }
    // (in the background: never in the way of the window or of the person's own work)
    unsafe { std::os::unix::process::CommandExt::pre_exec(&mut c, || { libc::setpriority(libc::PRIO_PROCESS, 0, 10); Ok(()) }); }
    let mut child = c.spawn().map_err(|e| format!("{cmd}: {e}"))?;
    // (both at once: a tool waits when nobody takes what it writes)
    fn read(r: Option<impl std::io::Read + Send + 'static>) -> std::thread::JoinHandle<String> { std::thread::spawn(move || { let mut b = vec![]; if let Some(mut r) = r { let _ = r.read_to_end(&mut b); } String::from_utf8_lossy(&b).into_owned() }) }
    let (out, err) = (read(child.stdout.take()), read(child.stderr.take()));
    let status = loop {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) { let _ = child.kill(); let _ = child.wait(); return Err("Cancelled".into()) }
        match child.try_wait() { Ok(Some(s)) => break s, Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)), Err(e) => return Err(e.to_string()) }
    };
    let (o, e) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if status.success() { Ok(o) } else {
        // (the program and what it was to do, then its last whole lines)
        let all = format!("{o}\n{e}"); let all: Vec<&str> = all.lines().filter(|l| !l.contains("A complete log of this run")).map(|l| l.trim_start_matches("npm error").trim()).filter(|l| !l.is_empty()).collect();
        let (mut n, mut from) = (0, all.len()); while from > 0 && (from == all.len() || n + all[from - 1].len() < 700) { from -= 1; n += all[from].len(); }
        Err(format!("{} {}: {}", Path::new(cmd).file_name().unwrap_or_default().to_string_lossy(), args.iter().take_while(|a| !a.starts_with("--") && !a.starts_with('/')).copied().collect::<Vec<_>>().join(" "), tail(&all[from..].join("\n"), 1000)))
    }
}
fn tail(s: &str, n: usize) -> String { let t = s.trim(); let k = t.char_indices().rev().nth(n).map(|x| x.0).unwrap_or(0); t[k..].to_string() }
/// This system, as release files name it.
pub fn system() -> (&'static str, &'static str) { (if cfg!(target_os = "macos") { "macos" } else { "linux" }, if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" }) }

/// Set up a recipe's server in `dir` (Tern's folder), with `path_env` as PATH. The program set up.
/// (Called by core/installs.rs, which asks for the person's yes.)
pub fn install(r: &Recipe, dir: &Path, path_env: &str, cancel: &std::sync::atomic::AtomicBool, step: &dyn Fn(&str)) -> Result<PathBuf, String> {
    if let Some(rt) = &r.runtime { if r.group != "java" && !matches!(r.install, Install::Go(_)) { runtime_ok(rt, r.label, path_env)?; } }
    // another set-up into the same folder runs: this one waits for it (npm's helpers share one folder)
    let _one = alone_in(r, dir, cancel, &|| step(&format!("Waiting for another set-up to finish before {}…", r.label)))?;
    // (npm and Composer make everything they know of again: a helper that was removed does not come back with this one)
    let not_here: Vec<&Recipe> = RECIPES.iter().chain(PARTS).chain(super::files::formatters::RECIPES).filter(|o| o.id != r.id && matches!(o.install, Install::Npm(_) | Install::Composer(_)) && folder_of(o, dir) == folder_of(r, dir) && tern_copy(o, dir).is_none()).collect();
    if cancel.load(std::sync::atomic::Ordering::Relaxed) { return Err("Cancelled".into()) }
    let env = [("PATH", path_env.to_string())];
    let found = |dir: &Path| tern_copy(r, dir);
    match r.install {
        Install::Npm(pkgs) => {
            step(&format!("Installing {} with npm…", r.label));
            let npm = on_path(path_env, "npm").ok_or_else(|| format!("npm is needed for {} — Install Node ({})", r.label, NODE.url))?;
            let d = dir.to_string_lossy().to_string();
            let mut args = vec!["install", "--prefix", d.as_str(), "--no-audit", "--no-fund", "--loglevel=error"]; args.extend(pkgs.iter().copied());
            // (without a connection npm waits for package after package, minutes: then it is only asked for what it has in its cache)
            if run(&npm.to_string_lossy(), &["ping", "--loglevel=error", "--fetch-retries=1", "--fetch-retry-mintimeout=1000"], dir, &env, cancel).is_err_and(|e| installs::no_network(&e)) { args.push("--offline"); }
            run(&npm.to_string_lossy(), &args, dir, &env, cancel)?;
        }
        Install::Pip(pkg) => {
            step(&format!("Installing {} with pip…", r.label));
            let venv = dir.join("py").join(r.group);
            let py = on_path(path_env, "python3").filter(|p| !mac_stub(p)).ok_or_else(|| format!("Python 3 is needed for {} — Install Python ({})", r.label, PYTHON.url))?;
            let done = run(&py.to_string_lossy(), &["-m", "venv", &venv.to_string_lossy()], dir, &env, cancel)
                .and_then(|_| run(&venv.join("bin/python").to_string_lossy(), &["-m", "pip", "install", "--disable-pip-version-check", "-q", "--upgrade", pkg], dir, &env, cancel));
            // (half an environment is not left behind; one that worked before stays)
            if done.is_err() && found(dir).is_none() { let _ = std::fs::remove_dir_all(&venv); } done?;
        }
        Install::Go(module) => {
            step(&format!("Installing {} with go install…", r.label));
            let go = go_for(r.runtime.as_ref().unwrap_or(&GO), r.label, path_env)?;
            // (it never fetches another Go by itself; Tern's own Go builds in a folder of Tern's, not in the person's home)
            let path = format!("{}:{path_env}", go.parent().unwrap_or(Path::new("")).display());
            let mut env = vec![("PATH", path), ("GOBIN", dir.join("go/bin").to_string_lossy().to_string()), ("GOTOOLCHAIN", "local".to_string())];
            let tmp = dir.join(".go-build"); let own = go.starts_with(dir);
            if own { for (k, d) in [("GOPATH", "path"), ("GOCACHE", "cache")] { env.push((k, tmp.join(d).to_string_lossy().to_string())); } env.push(("GOFLAGS", "-modcacherw".into())); }
            let done = run(&go.to_string_lossy(), &["install", module], dir, &env, cancel);
            if own { let _ = std::fs::remove_dir_all(&tmp); } done?;
        }
        Install::Composer(pkg) => {
            step(&format!("Installing {} with Composer…", r.label));
            let c = on_path(path_env, "composer").ok_or_else(|| format!("Composer is needed for {} — Install Composer (https://getcomposer.org)", r.label))?;
            run(&c.to_string_lossy(), &["global", "require", "--no-interaction", "--no-progress", pkg], dir, &[("PATH", path_env.to_string()), ("COMPOSER_HOME", dir.join("composer").to_string_lossy().to_string())], cancel)?;
        }
        Install::Rustup(component, assets) => {
            match on_path(path_env, "rustup") {
                Some(rustup) => { step(&format!("Adding {component} to your Rust toolchain…")); run(&rustup.to_string_lossy(), &["component", "add", component], dir, &env, cancel)?; return Ok(rustup) }
                None => { download(r, assets, dir, cancel, step)?; }
            }
        }
        Install::Download(assets) => { download(r, assets, dir, cancel, step)?; }
    }
    for (o, (b, _)) in not_here.iter().flat_map(|o| o.bins.iter().map(move |b| (o, b))) { installs::remove_folder(&folder_of(o, dir).join(if matches!(o.install, Install::Npm(_)) { "node_modules/.bin" } else { "vendor/bin" }).join(b))?; }
    if r.group == "java" { return if dir.join("java").join(COMPLETE).is_file() { Ok(dir.join("java/plugins")) } else { Err(format!("{} was not set up completely: Install tries again", r.label)) } }
    found(dir).ok_or_else(|| format!("{} was installed, but its program ({}) is not where it should be", r.label, r.bins.first().map(|b| b.0).unwrap_or("")))
}
/// A release file for this system: fetched (Tern's HTTPS, 3 tries), checked against its SHA-256, unpacked into a new folder
/// next to Tern's (`<dir>/.<group>-new`), its program checked and made runnable, marked complete, and only then put in
/// place of the old one (`<dir>/<group>/`, removed after). A file that does not match is deleted, never run; a
/// cancelled or failed set-up leaves the old install as it was and never counts as installed.
fn download(r: &Recipe, assets: &[Asset], dir: &Path, cancel: &std::sync::atomic::AtomicBool, step: &dyn Fn(&str)) -> Result<(), String> {
    let (os, arch) = system();
    let a = assets.iter().find(|a| (a.os.is_empty() || a.os == os) && (a.arch.is_empty() || a.arch == arch)).ok_or_else(|| format!("{} has no release for this system ({os} {arch}): install it yourself and Tern uses it", r.label))?;
    let tmp = dir.join(format!(".{}-download", own_folder(r)));
    // (0.9.8) Tern's own HTTPS (no curl program), tried 3 times; (0.9.1) checked and unpacked from the file, never
    // read whole into memory (Kotlin LSP is about 360 MB); (0.15.0) its progress said
    crate::core::http::download_checked(r.label, a.url, a.sha256, &tmp, cancel, step)?;
    step(&format!("Unpacking {}…", r.label));
    let new = dir.join(format!(".{}-new", own_folder(r)));
    let res = unpack_into(r, a, &tmp, &new, cancel);
    let _ = std::fs::remove_file(&tmp);
    if let Err(e) = res { let _ = std::fs::remove_dir_all(&new); return Err(e) }
    put_in_place(&new, &dir.join(own_folder(r)))
}
/// A file's SHA-256, read in pieces (stops when cancelled).
#[cfg(test)]
fn sha256_of(f: &Path, cancel: &std::sync::atomic::AtomicBool) -> Result<String, String> { crate::core::http::sha256_file(f, cancel) }
/// Unpacks a checked release file into `new` (emptied first): its program must be there; then it is marked complete.
fn unpack_into(r: &Recipe, a: &Asset, file: &Path, new: &Path, cancel: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(new); std::fs::create_dir_all(new).map_err(|e| e.to_string())?;
    match a.pack {
        Pack::Gz => { let mut d = flate2::read::GzDecoder::new(std::fs::File::open(file).map_err(|e| e.to_string())?); let p = new.join(a.bin); if let Some(pd) = p.parent() { let _ = std::fs::create_dir_all(pd); } let mut w = std::fs::File::create(&p).map_err(|e| e.to_string())?; std::io::copy(&mut d, &mut w).map_err(|e| e.to_string())?; }
        Pack::Zip => unzip(std::fs::File::open(file).map_err(|e| e.to_string())?, new, cancel)?,
        Pack::TarGz => run("tar", &["-xzf", &file.to_string_lossy(), "-C", &new.to_string_lossy()], new, &[("PATH", login_path())], cancel).map(|_| ())?,
        Pack::File => { let p = new.join(a.bin); if let Some(pd) = p.parent() { let _ = std::fs::create_dir_all(pd); } std::fs::copy(file, &p).map_err(|e| e.to_string())?; }
    }
    if cancel.load(std::sync::atomic::Ordering::Relaxed) { return Err("Cancelled".into()) }
    let bin = new.join(a.bin);
    if bin.is_file() { if a.pack != Pack::File { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?; } }
    else if !bin.is_dir() { return Err(format!("The download of {} does not have {} in it: not installed", r.label, a.bin)) }
    std::fs::write(new.join(COMPLETE), a.url).map_err(|e| e.to_string())
}
/// The new folder in place of the old one: the old one moved aside, the new one renamed in (the old one back when that
/// fails), the old one removed last.
pub(crate) fn put_in_place(new: &Path, dest: &Path) -> Result<(), String> {
    let old = dest.with_file_name(format!(".{}-old", dest.file_name().unwrap_or_default().to_string_lossy()));
    let _ = std::fs::remove_dir_all(&old);
    let had = dest.exists();
    if had { std::fs::rename(dest, &old).map_err(|e| { let _ = std::fs::remove_dir_all(new); format!("{}: {e}", dest.display()) })?; }
    if let Err(e) = std::fs::rename(new, dest) { if had { let _ = std::fs::rename(&old, dest); } let _ = std::fs::remove_dir_all(new); return Err(format!("{}: {e}", dest.display())) }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}
/// A zip archive into a folder: files with their modes, and its symbolic links as links (Kotlin LSP's Java has
/// some); a name or a link that would lead outside the folder is skipped. (0.9.1) Links are followed as the system
/// follows them, not only by their text: a link through another link (`d -> ..`, then `z -> d/..`) that ends outside
/// is removed, and nothing is ever written through one.
fn unzip<R: std::io::Read + std::io::Seek>(from: R, dest: &Path, cancel: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    let mut z = zip::ZipArchive::new(from).map_err(|e| e.to_string())?;
    let root = std::fs::canonicalize(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let mut links: Vec<PathBuf> = vec![];
    for i in 0..z.len() {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) { return Err("Cancelled".into()) }
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = f.enclosed_name() else { continue };
        let out = dest.join(rel);
        // (where it really goes, through any links made so far)
        if !really_inside(&root, &out) { continue }
        if f.is_dir() { let _ = std::fs::create_dir_all(&out); continue }
        if let Some(p) = out.parent() { let _ = std::fs::create_dir_all(p); }
        if f.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            let mut target = String::new(); std::io::Read::read_to_string(&mut f, &mut target).map_err(|e| e.to_string())?;
            if !link_stays_inside(dest, &out, &target) { continue }
            let _ = std::fs::remove_file(&out);
            std::os::unix::fs::symlink(&target, &out).map_err(|e| format!("{}: {e}", out.display()))?;
            // a link through another one that leads out: removed at once
            if std::fs::canonicalize(&out).is_ok_and(|t| !t.starts_with(&root)) { let _ = std::fs::remove_file(&out); continue }
            links.push(out);
            continue
        }
        // (never written through a link: a link in its place is replaced by the file)
        if std::fs::symlink_metadata(&out).is_ok_and(|m| m.file_type().is_symlink()) { let _ = std::fs::remove_file(&out); }
        let mut w = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        std::io::copy(&mut f, &mut w).map_err(|e| e.to_string())?;
        if let Some(m) = f.unix_mode() { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(m & 0o777)); }
    }
    // every link once all is there: one that ends outside (or nowhere) is removed
    for l in links { if !std::fs::canonicalize(&l).is_ok_and(|t| t.starts_with(&root)) { let _ = std::fs::remove_file(&l); } }
    Ok(())
}
/// Whether a path, followed through the links that exist now, stays inside `root` (canonical): its deepest existing
/// folder is resolved by the system; one that cannot be resolved counts as outside.
fn really_inside(root: &Path, p: &Path) -> bool {
    let mut cur = p.parent();
    while let Some(c) = cur {
        if std::fs::symlink_metadata(c).is_ok() { return std::fs::canonicalize(c).is_ok_and(|x| x.starts_with(root)) }
        cur = c.parent();
    }
    false
}
/// Whether a link at `at` to `target` (relative) points inside `root`.
fn link_stays_inside(root: &Path, at: &Path, target: &str) -> bool {
    if target.is_empty() || Path::new(target).is_absolute() { return false }
    let mut p: Vec<std::ffi::OsString> = at.parent().unwrap_or(root).components().map(|c| c.as_os_str().to_owned()).collect();
    for c in Path::new(target).components() {
        match c { std::path::Component::ParentDir => { if p.pop().is_none() { return false } } std::path::Component::Normal(x) => p.push(x.to_owned()), _ => {} }
    }
    p.iter().collect::<PathBuf>().starts_with(root)
}

// ---------------------------------------------------------------------------------------------------- memory
/// The memory a process uses (its resident size, in KB), as `ps` says.
pub fn rss_kb(pid: u32) -> Option<u64> {
    // (0.9.8) Linux: read from /proc (a minimal server has no `ps`)
    if cfg!(target_os = "linux") { return std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?.lines().find_map(|l| l.strip_prefix("VmRSS:")).and_then(|v| v.split_whitespace().next()).and_then(|n| n.parse().ok()) }
    let o = Command::new("ps").args(["-o", "rss=", "-p", &pid.to_string()]).output().ok()?;
    String::from_utf8_lossy(&o.stdout).trim().parse().ok()
}
/// "612 MB", "1.4 GB".
pub fn mem_text(kb: u64) -> String { if kb >= 1024 * 1024 { format!("{:.1} GB", kb as f64 / 1048576.0) } else { format!("{} MB", (kb + 512) / 1024) } }

/// For Settings → Languages & Tools on any machine: each recipe, and whether its server is here.
pub fn report(root: &str, java_home: &str) -> Value {
    Value::Array(groups().filter_map(engine_here).map(|r| {
        let f = find(r.group, root, java_home);
        // (0.18.2) the one that is used here, not only the suggested one
        let r = f.as_ref().ok().and_then(|s| product_of(r.group, &s.bin)).unwrap_or(r);
        // (0.9.1) a copy passed over for its version: why (Settings shows it under the row)
        let why = match &f { Ok(s) => s.note.clone(), Err(e) => e.split_once(" — ").map(|x| x.1.to_string()) };
        json!({"group": r.group, "id": r.id, "language": r.language, "label": r.label, "note": r.note, "found": f.as_ref().ok().map(|s| s.bin.to_string_lossy().to_string()), "missing": f.err(), "install": install_state(r.group), "why": why,
            // (0.9.1) off for this project unless the user turns it on (Ruff without the project's Ruff config)
            "auto_off": off_by_default(r.group, Path::new(root))})
    }).collect())
}

/// Settings' list for a project here or on another machine (that machine looks; an older Tern there is asked for its
/// four servers the old way). Waits.
pub fn report_any(root: &str, java_home: &str) -> Value {
    if !super::remote::is_remote(root) { return report(root, java_home) }
    match super::remote::call(root, "lsp_report", json!({"root": root, "java_home": java_home})) {
        Ok(v) => v,
        Err(e) if e.contains("does not know") => Value::Array(["intelephense", "vtsls", "basedpyright", "rust-analyzer"].iter().filter_map(|i| recipe_id(i)).map(|r| {
            let f = super::remote::call(root, "lsp_server", json!({"lang": r.group, "root": root}));
            json!({"group": r.group, "language": r.language, "label": r.label, "note": r.note, "found": f.as_ref().ok().map(|v| v[0].clone()), "missing": f.err(), "install": {"state": "none"}, "old": true})
        }).collect()),
        Err(e) => json!({"error": e}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Every language Tern highlights with a common server has a recipe; the defaults are the light ones the plan
    /// chose (Intelephense, vtsls, basedpyright, gopls…), with the runtime each needs.
    /// (0.18.2) What every helper downloads, and from whom, can be said.
    #[test]
    fn every_helper_says_what_it_downloads() {
        for r in RECIPES { let p = installs::part_of(r.id).unwrap_or_else(|| panic!("{}", r.id)); assert!(p.size.contains("MB") && !p.from.is_empty(), "{}", p.id); }
    }
    #[test]
    fn every_common_language_has_a_recipe() {
        for (f, g, label) in [("a.php", "php", "PHPantom"), ("a.ts", "ts", "vtsls"), ("a.jsx", "ts", "vtsls"), ("a.vue", "vue", "Vue language server"), ("a.py", "py", "Pyrefly"), ("a.go", "go", "gopls"),
            ("a.rs", "rs", "rust-analyzer"), ("A.java", "java", "Eclipse JDT LS"), ("a.cpp", "c", "clangd"), ("a.h", "c", "clangd"), ("a.scss", "css", "CSS language server"), ("a.html", "html", "HTML language server"),
            ("a.json", "json", "JSON language server"), ("a.yaml", "yaml", "YAML language server"), ("a.sh", "sh", "Bash language server"), ("v.blade.php", "php", "PHPantom")] {
            let (_, grp) = lang_of(&format!("/p/{f}")).unwrap_or_else(|| panic!("{f}"));
            assert_eq!(grp, g, "{f}");
            assert_eq!(recipe(grp).unwrap().label, label, "{f}");
        }
        assert!(recipe("php").unwrap().runtime.is_none(), "no Node for PHP"); assert_eq!(recipe_id("intelephense").unwrap().runtime.unwrap().name, "Node");
        assert!(matches!(recipe_id("basedpyright").unwrap().install, Install::Pip(p) if p.starts_with("basedpyright==")));
        assert!(matches!(recipe("go").unwrap().install, Install::Go(m) if m.contains("/gopls@v")));
        // downloads are pinned and checked
        for r in RECIPES.iter().chain(PARTS) { if let Install::Download(a) | Install::Rustup(_, a) = r.install { for x in a { assert_eq!(x.sha256.len(), 64, "{}", x.url); assert!(x.url.starts_with("https://")); } } }
        // Laravel LSP joins PHP's in a Laravel project only, and not next to PHPantom, which knows Laravel itself
        let d = std::env::temp_dir().join(format!("tern-recipes-lara-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
        let root = d.to_string_lossy().to_string();
        assert!(extra_groups(&root, &format!("{root}/app/A.php")).is_empty());
        std::fs::write(d.join("artisan"), "").unwrap(); let (a, v) = (format!("{root}/app/A.php"), format!("{root}/v.blade.php"));
        set_in_use(&root, "php", Some("phpantom")); assert!(extra_groups(&root, &a).is_empty()); assert_eq!(lang_of(&v), Some(("blade", "php")));
        set_in_use(&root, "php", Some("intelephense")); assert_eq!(extra_groups(&root, &a), vec!["laravel"]); assert_eq!(lang_of(&v), Some(("blade", "laravel"))); assert_eq!(lang_of("/other/v.blade.php"), Some(("blade", "php")));
        assert!(find("laravel", "/nowhere", "").unwrap_err().starts_with("not-needed"));
        let _ = std::fs::remove_dir_all(&d);
        assert!(lang_of("/p/notes.txt").is_none());
    }
    /// Versions as programs print them, and the plain message when one is too old or missing.
    #[test]
    fn runtimes_are_checked_with_a_plain_message() {
        assert_eq!(parse_version("v20.11.1"), Some((20, 11)));
        assert_eq!(parse_version("Python 3.12.1"), Some((3, 12)));
        assert_eq!(parse_version("go version go1.22.3 darwin/arm64"), Some((1, 22)));
        assert_eq!(parse_version("openjdk version \"21.0.2\" 2024-01-16"), Some((21, 0)));
        assert_eq!(parse_version("java version \"1.8.0_351\""), Some((8, 0)));
        assert_eq!(parse_version("PHP 8.3.4 (cli)"), Some((8, 3)));
        // a fake old node on a PATH of its own
        let d = std::env::temp_dir().join(format!("tern-recipes-rt-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let node = d.join("node"); std::fs::write(&node, "#!/bin/sh\necho v16.20.0\n").unwrap();
        use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755)).unwrap();
        let p = format!("{}:/usr/bin:/bin", d.to_string_lossy());
        let e = runtime_ok(&NODE, "Intelephense", &p).unwrap_err();
        assert_eq!(e, "Node 18 or newer is needed for Intelephense (this machine has 16.20) — Install Node (https://nodejs.org)");
        std::fs::write(&node, "#!/bin/sh\necho v22.1.0\n").unwrap();
        assert!(runtime_ok(&NODE, "Intelephense", &p).is_ok());
        let e = runtime_ok(&GO, "gopls", "/nonexistent").unwrap_err();
        assert!(e.starts_with("Go 1.27 or newer is needed for gopls — Install Go"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// The project's virtualenv is found where it usually is (.venv, venv, Poetry's own folder) and its
    /// interpreter goes to basedpyright.
    #[test]
    fn the_projects_virtualenv_is_found() {
        let d = std::env::temp_dir().join(format!("tern-recipes-venv-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let mk = |p: &Path| { std::fs::create_dir_all(p.join("bin")).unwrap(); std::fs::write(p.join("pyvenv.cfg"), "home = /usr/bin\n").unwrap(); std::fs::write(p.join("bin/python"), "").unwrap(); use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(p.join("bin/python"), std::fs::Permissions::from_mode(0o755)).unwrap(); };
        let (a, b, c, home) = (d.join("uvproj"), d.join("plain"), d.join("poetry"), d.join("home"));
        mk(&a.join(".venv")); mk(&b.join("venv"));
        std::fs::create_dir_all(&c).unwrap(); std::fs::write(c.join("pyproject.toml"), "[tool.poetry]\nname = \"My_App\"\n").unwrap();
        mk(&home.join("Library/Caches/pypoetry/virtualenvs/my-app-AbC123-py3.12"));
        let h = home.to_string_lossy().to_string();
        assert_eq!(python_env(&a, &h).unwrap().interpreter, a.join(".venv/bin/python"));
        assert_eq!(python_env(&b, &h).unwrap().venv, b.join("venv"));
        assert_eq!(python_env(&c, &h).unwrap().venv, home.join("Library/Caches/pypoetry/virtualenvs/my-app-AbC123-py3.12"));
        assert!(python_env(&d.join("none"), &h).is_none());
        // and basedpyright gets it
        let srv = d.join("servers"); std::fs::create_dir_all(srv.join("py/py/bin")).unwrap(); std::fs::write(srv.join("py/py/bin/basedpyright-langserver"), "").unwrap();
        let s = find_in("py", &a.to_string_lossy(), "", &srv).unwrap();
        assert_eq!(s.bin, srv.join("py/py/bin/basedpyright-langserver"));
        assert_eq!(s.settings["python"]["pythonPath"], a.join(".venv/bin/python").to_string_lossy().as_ref());
        assert_eq!((&s.settings["basedpyright"]["analysis"]["diagnosticMode"], &s.settings["basedpyright"]["analysis"]["typeCheckingMode"]), (&json!("openFilesOnly"), &json!("standard")));
        // (0.9.1 review) a .venv whose python links to an interpreter that is gone is no environment: said, never used
        let broken = d.join("broken"); std::fs::create_dir_all(broken.join(".venv/bin")).unwrap(); std::fs::write(broken.join(".venv/pyvenv.cfg"), "version = 3.11.2\n").unwrap();
        std::os::unix::fs::symlink("/nonexistent/python3.11", broken.join(".venv/bin/python")).unwrap();
        assert!(python_env(&broken, &h).is_none(), "a broken link is not an interpreter");
        assert!(broken_venv(&broken).is_some_and(|(v, why)| v == broken.join(".venv") && why.contains("/nonexistent/python3.11")));
        assert!(broken_venv(&a).is_none() && python_runs(&a.join(".venv/bin/python")));
        let _ = std::fs::remove_dir_all(&d);
    }
    fn put(p: PathBuf, body: &str) -> PathBuf { std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(&p, body).unwrap(); use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); p }
    /// (0.18.2) A language with several engines: whoever has one keeps it (Tern set it up, or it is on PATH), nobody is switched by
    /// itself; with none, the suggested one is asked for. Pyrefly gets the project's environment and ty works next to it.
    #[test]
    fn who_has_an_engine_keeps_it() {
        let d = std::env::temp_dir().join(format!("tern-recipes-choice-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); let (dir, proj) = (d.join("servers"), d.join("proj"));
        put(proj.join(".venv/pyvenv.cfg"), ""); put(proj.join(".venv/bin/python"), ""); put(proj.join("requirements.txt"), "Django>=5\n"); let root = proj.to_string_lossy().to_string();
        let find = |g: &str| find_with(g, &root, "", &dir, "/usr/bin:/bin"); let is = |g: &str| find(g).map(|s| product_of(g, &s.bin).unwrap().id);
        assert_eq!((is("php"), is("py")), (Err("not-installed:PHPantom".into()), Err("not-installed:Pyrefly".into())));
        let old = put(dir.join("py/py/bin/basedpyright-langserver"), ""); put(dir.join("py/ruff/bin/ruff"), ""); assert_eq!(is("py"), Ok("basedpyright"));
        // set up next to it: the folder pip filled stays, the old one goes on being used until the person chooses
        put(dir.join("pyrefly/pyrefly"), ""); assert_eq!(is("py"), Ok("basedpyright"), "not whole yet"); put(dir.join("pyrefly").join(COMPLETE), ""); assert_eq!(is("py"), Ok("basedpyright")); std::fs::remove_file(&old).unwrap(); assert_eq!(is("py"), Ok("pyrefly"));
        assert_eq!((own_folder(recipe_id("pyrefly").unwrap()), own_folder(recipe("rs").unwrap()), own_folder(recipe("ty").unwrap())), ("pyrefly", "rs", "ty"));
        let s = find("py").unwrap(); assert_eq!(s.args, ["lsp", "--workspace-indexing-limit", "50000"]); let i = s.init.unwrap(); assert_eq!((&i["pythonPath"], &i["pyrefly"]), (&json!(proj.join(".venv/bin/python").to_string_lossy()), &Value::Null), "Django's types only when they are here");
        put(dir.join("django-stubs").join(COMPLETE), ""); let types = json!([dir.join("django-stubs").to_string_lossy()]); assert_eq!(find("py").unwrap().init.unwrap()["pyrefly"]["extraSearchPaths"], types); assert_eq!(find("py").unwrap().rt.unwrap().0, "python");
        put(dir.join(TY.iter().find(|a| (a.os, a.arch) == system()).map(|a| Path::new("ty").join(a.bin)).unwrap()), ""); put(dir.join("ty").join(COMPLETE), "");
        let t = find("ty").unwrap().init.unwrap(); assert_eq!((&t["diagnosticMode"], &t["configuration"]["environment"]["python"], &t["configuration"]["environment"]["extra-paths"]), (&json!("off"), &json!(proj.join(".venv").to_string_lossy()), &types));
        // the project has Django's types itself: its own are used
        std::fs::create_dir_all(proj.join(".venv/lib/python3.13/site-packages/django-stubs")).unwrap(); assert_eq!(find("py").unwrap().init.unwrap()["pyrefly"], Value::Null);
        // ty joins Pyrefly only
        let a = format!("{root}/a.py"); set_in_use(&root, "ty", Some("ty")); set_in_use(&root, "py", Some("basedpyright")); assert!(extra_groups(&root, &a).is_empty()); set_in_use(&root, "py", Some("pyrefly")); assert_eq!(extra_groups(&root, &a), ["ty"]);
        assert_eq!((crate::core::lsp::lang_info(&a).unwrap().label, crate::core::lsp::lang_info("/elsewhere/a.py").unwrap().label), ("Pyrefly", "Pyrefly")); set_in_use(&root, "py", Some("basedpyright")); assert_eq!(crate::core::lsp::lang_info(&a).unwrap().label, "basedpyright");
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn a_django_project_is_known_by_its_packages() {
        let d = std::env::temp_dir().join(format!("tern-recipes-dj-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        for (n, f, t, yes) in [("a", "requirements.txt", "requests\ndjango==5.1\n", true), ("b", "requirements.txt", "django-filter==2\n", false), ("c", "pyproject.toml", "dependencies = [\"Django>=5\"]\n", true), ("d", "manage.py", "", true), ("e", "pyproject.toml", "name = \"mydjango\"\n", false), ("f", "pyproject.toml", "[tool.poetry.dependencies]\ndjango = \"^5\"\n", true)] {
            put(d.join(n).join(f), t); let r = d.join(n).to_string_lossy().to_string(); assert_eq!(uses_django(&r, &r), yes, "{n}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.18.2) What Go builds is built with a Go that is new enough, which never fetches another by itself; Tern's own builds in a
    /// folder of Tern's that goes away again. With none here, the one to get is said.
    #[test]
    fn go_never_fetches_another_go() {
        let d = std::env::temp_dir().join(format!("tern-recipes-go-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); let dir = d.join("servers");
        let go = |at: PathBuf, v: &str| put(at, &format!("#!/bin/sh\nif [ \"$1\" = version ]; then echo 'go version go{v} darwin/arm64'; else mkdir -p \"$GOBIN\" \"$GOPATH/mod\"; echo \"$GOTOOLCHAIN $GOPATH $2\" > \"$GOBIN/gopls\"; chmod +x \"$GOBIN/gopls\"; fi\n"));
        go(d.join("old/go"), "1.24.2"); let own = go(dir.join("go-sdk/go/bin/go"), "1.27.5"); let path = format!("{}:/usr/bin:/bin", d.join("old").display()); let no = std::sync::atomic::AtomicBool::new(false);
        let r = recipe("go").unwrap(); let e = install(r, &dir, &path, &no, &|_| {}).unwrap_err(); assert_eq!(e, "Go 1.27 or newer is needed for gopls (this machine has 1.24) — Install Go (https://go.dev/dl/)");
        let b = install(r, &dir, &format!("{path}:{}", own.parent().unwrap().display()), &no, &|_| {}).unwrap();
        assert_eq!(std::fs::read_to_string(b).unwrap(), format!("local {} golang.org/x/tools/gopls@v0.25.0\n", dir.join(".go-build/path").display())); assert!(!dir.join(".go-build").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
    /// gopls: no hints in the text unless turned on; the project's build tags as Go takes them.
    #[test]
    fn pythons_problems_are_few_unless_asked_for() {
        let few = json!({"python": {"analysis": {"diagnosticMode": "openFilesOnly"}, "pyrefly": {"extraSearchPaths": ["/types"]}}});
        let mut s = Start { settings: few.clone(), init: Some(few["python"].clone()), ..Default::default() }; crate::core::lsp::py_all(&mut s);
        for p in [&s.settings["python"], s.init.as_ref().unwrap()] { assert_eq!((&p["pyrefly"]["typeCheckingMode"], &p["pyrefly"]["extraSearchPaths"][0]), (&json!("default"), &json!("/types"))); }
        let mut s = Start { settings: json!({"python": {"analysis": {"typeCheckingMode": "standard"}}, "basedpyright": {"analysis": {"typeCheckingMode": "standard"}}}), ..Default::default() }; crate::core::lsp::py_all(&mut s);
        assert_eq!((&s.settings["basedpyright"]["analysis"]["typeCheckingMode"], &s.settings["python"]["pyrefly"]), (&json!("recommended"), &serde_json::Value::Null));
    }
    #[test]
    fn go_settings_follow_the_person() {
        let mut s = Start::default(); crate::core::lsp::go_settings(&mut s, false, ""); assert_eq!(s.settings, json!({"gopls": {"semanticTokens": true}}));
        crate::core::lsp::go_settings(&mut s, true, "integration, linux"); assert_eq!((&s.settings["gopls"]["buildFlags"], &s.init.unwrap()["hints"]["parameterNames"]), (&json!(["-tags=integration,linux"]), &json!(true)));
    }
    /// (0.9.1 review) Ruff starts by itself only in projects that configure it (it was set up with pip and started for
    /// every Python project without a formatter's config); the user can turn it on for all, or off.
    #[test]
    fn ruff_runs_only_where_the_project_configures_it() {
        let d = std::env::temp_dir().join(format!("tern-recipes-ruff-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let mk = |n: &str, f: &[(&str, &str)]| { let p = d.join(n); std::fs::create_dir_all(&p).unwrap(); for (k, v) in f { std::fs::write(p.join(k), v).unwrap(); } p.to_string_lossy().to_string() };
        let plain = mk("plain", &[("pyproject.toml", "[project]\nname = \"x\"\n")]);
        let conf = mk("conf", &[("pyproject.toml", "[tool.ruff]\nline-length = 100\n")]);
        let toml = mk("toml", &[("ruff.toml", "")]); let dot = mk("dot", &[(".ruff.toml", "")]);
        set_user_on(&[]);
        assert!(extra_groups(&plain, &format!("{plain}/a.py")).is_empty(), "no Ruff config: not started");
        for r in [&conf, &toml, &dot] { assert_eq!(extra_groups(r, &format!("{r}/a.py")), vec!["ruff"], "{r}"); }
        assert!(off_by_default("ruff", Path::new(&plain)) && !off_by_default("ruff", Path::new(&conf)) && !off_by_default("py", Path::new(&plain)));
        set_user_on(&["ruff".to_string()]);
        assert_eq!(extra_groups(&plain, &format!("{plain}/a.py")), vec!["ruff"], "turned on: every Python project");
        assert!(extra_groups(&plain, &format!("{plain}/a.js")).is_empty());
        set_user_on(&[]);
        let _ = std::fs::remove_dir_all(&d);
    }
    /// The install flow into a folder of its own: npm (a stand-in npm), a download checked against its SHA-256 (a
    /// file that does not match is never kept), and a runtime that is too old stops it with the plain message.
    #[test]
    fn servers_install_into_terns_folder_and_downloads_are_checked() {
        let d = std::env::temp_dir().join(format!("tern-recipes-inst-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let (bin, dir) = (d.join("bin"), d.join("servers")); std::fs::create_dir_all(&bin).unwrap();
        use std::os::unix::fs::PermissionsExt;
        let script = |name: &str, body: &str| { let p = bin.join(name); std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap(); std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); };
        script("node", "echo v20.0.0");
        // npm install --prefix <dir> …: makes node_modules/.bin/<bin>, records its arguments
        script("npm", "echo \"$@\" > \"$3/npm-args\"; mkdir -p \"$3/node_modules/.bin\"; printf '#!/bin/sh\\n' > \"$3/node_modules/.bin/yaml-language-server\"; chmod +x \"$3/node_modules/.bin/yaml-language-server\"");
        let path_env = format!("{}:/usr/bin:/bin", bin.to_string_lossy());
        let no = std::sync::atomic::AtomicBool::new(false);
        let steps = Mutex::new(vec![]);
        let r = recipe("yaml").unwrap();
        let got = install(r, &dir, &path_env, &no, &|s| steps.lock().unwrap().push(s.to_string())).unwrap();
        assert_eq!(got, dir.join("node_modules/.bin/yaml-language-server"));
        let args = std::fs::read_to_string(dir.join("npm-args")).unwrap();
        assert!(args.starts_with(&format!("install --prefix {}", dir.to_string_lossy())) && args.contains("yaml-language-server@1.25.0") && !args.contains("-g"), "{args}");
        assert!(steps.lock().unwrap()[0].contains("Installing YAML language server"));
        // a download: the right one is unpacked and runnable; a wrong checksum keeps nothing
        let payload = b"#!/bin/sh\necho ra\n";
        let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast()); std::io::Write::write_all(&mut gz, payload).unwrap(); let gz = gz.finish().unwrap();
        let file = d.join("ra.gz"); std::fs::write(&file, &gz).unwrap();
        let url: &'static str = Box::leak(format!("file://{}", file.to_string_lossy()).into_boxed_str());
        let sum: &'static str = Box::leak(hex::encode(sha2::Sha256::digest(&gz)).into_boxed_str());
        let assets: &'static [Asset] = Box::leak(vec![Asset { os: "", arch: "", url, sha256: sum, pack: Pack::Gz, bin: "fake-ra" }].into_boxed_slice());
        let fake = Recipe { id: "fakera", group: "fakera", language: "Fake", label: "Fake RA", bins: &[("fake-ra", &[])], install: Install::Download(assets), runtime: None, note: "" };
        let p = install(&fake, &dir, &path_env, &no, &|_| {}).unwrap();
        assert_eq!(p, dir.join("fakera/fake-ra"));
        assert_eq!(std::fs::read(&p).unwrap(), payload);
        assert!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o111 != 0, "runnable");
        let bad: &'static [Asset] = Box::leak(vec![Asset { sha256: "0000000000000000000000000000000000000000000000000000000000000000", ..assets[0] }].into_boxed_slice());
        let _ = std::fs::remove_dir_all(dir.join("fakera"));
        let e = install(&Recipe { install: Install::Download(bad), ..fake }, &dir, &path_env, &no, &|_| {}).unwrap_err();
        assert!(e.contains("did not match its checksum"), "{e}");
        assert!(!dir.join("fakera/fake-ra").exists() && !dir.join(".fakera-download").exists(), "nothing kept");
        // too old a runtime: stopped before anything runs, said plainly
        script("node", "echo v14.0.0");
        let e = install(recipe_id("intelephense").unwrap(), &dir, &path_env, &no, &|_| {}).unwrap_err();
        assert!(e.starts_with("Node 18 or newer is needed for Intelephense"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }
    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(vec![]);
        { let mut z = zip::ZipWriter::new(&mut buf); let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).unix_permissions(0o644);
          for (n, b) in files { z.start_file(*n, o).unwrap(); std::io::Write::write_all(&mut z, b).unwrap(); } z.finish().unwrap(); }
        buf.into_inner()
    }
    fn leak_asset(file: &Path, bytes: &[u8], pack: Pack, bin: &'static str) -> &'static [Asset] {
        std::fs::write(file, bytes).unwrap();
        let url: &'static str = Box::leak(format!("file://{}", file.to_string_lossy()).into_boxed_str());
        let sum: &'static str = Box::leak(hex::encode(sha2::Sha256::digest(bytes)).into_boxed_str());
        Box::leak(vec![Asset { os: "", arch: "", url, sha256: sum, pack, bin }].into_boxed_slice())
    }
    /// clangd's release unpacks to `clangd_<version>/bin/clangd`: the set-up finds it there (it looked only at
    /// `c/clangd` and always reported a failure). A download is put in place only once complete: a folder without its
    /// completion mark is not an install (Install repairs it), and a broken or cancelled new one leaves the old as it was.
    #[test]
    fn a_download_is_found_where_it_unpacks_and_installed_whole() {
        let d = std::env::temp_dir().join(format!("tern-recipes-atomic-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let dir = d.join("servers"); std::fs::create_dir_all(&dir).unwrap();
        let no = std::sync::atomic::AtomicBool::new(false);
        let good = zip_of(&[("clangd_9.9.9/bin/clangd", b"#!/bin/sh\necho clangd\n"), ("clangd_9.9.9/lib/clang/x.h", b"")]);
        let assets = leak_asset(&d.join("good.zip"), &good, Pack::Zip, "clangd_9.9.9/bin/clangd");
        let fake = Recipe { id: "fakec", group: "fakec", language: "Fake C", label: "Fake clangd", bins: &[("clangd", &[])], install: Install::Download(assets), runtime: None, note: "" };
        let p = install(&fake, &dir, "/usr/bin:/bin", &no, &|_| {}).unwrap();
        assert_eq!(p, dir.join("fakec/clangd_9.9.9/bin/clangd"));
        use std::os::unix::fs::PermissionsExt;
        assert!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o111 != 0, "runnable");
        assert!(dir.join("fakec").join(COMPLETE).is_file() && tern_copy(&fake, &dir) == Some(p.clone()));
        assert!(!dir.join(".fakec-new").exists() && !dir.join(".fakec-old").exists() && !dir.join(".fakec-download").exists(), "nothing left beside it");
        // the real clangd recipe looks where its release unpacks
        assert!(tern_bins(recipe("c").unwrap(), &dir).iter().any(|b| b.ends_with("c/clangd_23.1.0/bin/clangd")));
        // a new download without the program: not installed, the old one stays as it was
        let broken = zip_of(&[("README", b"nothing here")]);
        let bad = leak_asset(&d.join("broken.zip"), &broken, Pack::Zip, "clangd_9.9.9/bin/clangd");
        let e = install(&Recipe { install: Install::Download(bad), ..fake }, &dir, "/usr/bin:/bin", &no, &|_| {}).unwrap_err();
        assert!(e.contains("does not have"), "{e}");
        assert_eq!(tern_copy(&fake, &dir), Some(p.clone()), "the old install still works");
        // cancelled: nothing changes
        let yes = std::sync::atomic::AtomicBool::new(true);
        assert_eq!(install(&fake, &dir, "/usr/bin:/bin", &yes, &|_| {}).unwrap_err(), "Cancelled");
        assert_eq!(tern_copy(&fake, &dir), Some(p.clone()));
        // a folder left without its completion mark (a crash mid-way before 0.9.0's way) is not an install: Install repairs it
        std::fs::remove_file(dir.join("fakec").join(COMPLETE)).unwrap();
        assert_eq!(tern_copy(&fake, &dir), None, "an incomplete folder never counts as installed");
        assert_eq!(install(&fake, &dir, "/usr/bin:/bin", &no, &|_| {}).unwrap(), p, "Install sets it up again");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// Every npm-based helper installs into the same folder: one npm at a time there (two at once broke node_modules).
    #[test]
    fn helpers_sharing_a_folder_install_one_at_a_time() {
        let d = std::env::temp_dir().join(format!("tern-recipes-npmlock-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let (bin, dir) = (d.join("bin"), d.join("servers")); std::fs::create_dir_all(&bin).unwrap();
        use std::os::unix::fs::PermissionsExt;
        let script = |name: &str, body: &str| { let p = bin.join(name); std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap(); std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); };
        script("node", "echo v20.0.0");
        script("npm", "echo start >> \"$3/log\"; sleep 0.4; mkdir -p \"$3/node_modules/.bin\"; for b in yaml-language-server bash-language-server; do printf '#!/bin/sh\\n' > \"$3/node_modules/.bin/$b\"; chmod +x \"$3/node_modules/.bin/$b\"; done; echo end >> \"$3/log\"");
        let path_env = format!("{}:/usr/bin:/bin", bin.to_string_lossy());
        let hs: Vec<_> = ["yaml", "sh"].into_iter().map(|g| { let (dir, path_env) = (dir.clone(), path_env.clone()); std::thread::spawn(move || install(recipe(g).unwrap(), &dir, &path_env, &std::sync::atomic::AtomicBool::new(false), &|_| {})) }).collect();
        for h in hs { assert!(h.join().unwrap().is_ok()); }
        assert_eq!(std::fs::read_to_string(dir.join("log")).unwrap(), "start\nend\nstart\nend\n", "never two npm runs at once in one folder");
        assert_eq!(folder_of(recipe_id("intelephense").unwrap(), &dir), folder_of(recipe("css").unwrap(), &dir));
        assert_ne!(folder_of(recipe_id("basedpyright").unwrap(), &dir), folder_of(recipe_id("intelephense").unwrap(), &dir), "other folders: side by side");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.18.2) A helper that was removed stays away: npm and Composer bring back everything they know of with the next helper, and
    /// Tern used it again.
    #[test]
    fn a_removed_helper_does_not_come_back_with_the_next_one() {
        let d = std::env::temp_dir().join(format!("tern-recipes-gone-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); let (bin, dir) = (d.join("bin"), d.join("servers")); let no = std::sync::atomic::AtomicBool::new(false);
        put(bin.join("node"), "#!/bin/sh\necho v20.0.0\n");
        // as npm does it: all of package.json is made, whatever was asked for; without a connection it removes nothing
        put(bin.join("npm"), r#"#!/bin/sh
echo "$@" >> "$3/log"; [ "$1" = uninstall ] && exit 1; [ "$1" = install ] || exit 0
[ -f "$3/package.json" ] || printf '{"dependencies": {\n}}\n' > "$3/package.json"
for p in "$@"; do case "$p" in *@*.*) n="${p%@*}"; { printf '{"dependencies": {\n"%s": "^1",\n' "$n"; grep '^"' "$3/package.json" | grep -v "^\"$n\"" ; } | sed '$s/,$//' > "$3/new"; echo '}}' >> "$3/new"; mv "$3/new" "$3/package.json";; esac; done
mkdir -p "$3/node_modules/.bin"; for n in $(sed -n 's/^"\([^"]*\)".*/\1/p' "$3/package.json"); do mkdir -p "$3/node_modules/$n"; case "$n" in vscode-langservers-extracted) l="vscode-css-language-server vscode-html-language-server vscode-json-language-server";; *) l="$n";; esac; for b in $l; do echo x > "$3/node_modules/.bin/$b"; done; done
"#);
        let path = format!("{}:/usr/bin:/bin", bin.display()); let up = |g: &str| install(recipe(g).unwrap(), &dir, &path, &no, &|_| {}).unwrap(); let here = |g: &str| tern_copy(recipe(g).unwrap(), &dir).is_some();
        up("yaml"); up("css"); up("html"); assert!(here("yaml") && here("css") && here("html"));
        uninstall(recipe("yaml").unwrap(), &dir, &path).unwrap(); uninstall(recipe("html").unwrap(), &dir, &path).unwrap(); assert!(!here("yaml") && !here("html") && here("css"));
        assert!(std::fs::read_to_string(dir.join("log")).unwrap().contains(&format!("uninstall --prefix {}", dir.display())), "npm takes away what came with it too");
        up("sh"); assert!(here("sh") && here("css") && !here("yaml") && !here("html"), "back again: {:?}", (here("yaml"), here("html"))); assert!(!dir.join("node_modules/yaml-language-server").exists());
        up("html"); up("yaml"); assert!(here("yaml") && here("html"), "Install brings it");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.18.2) A set-up waits only for one into the same folder, not for every other on the machine.
    #[test]
    fn helpers_with_folders_of_their_own_install_side_by_side() {
        let d = std::env::temp_dir().join(format!("tern-recipes-side-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); let (bin, dir) = (d.join("bin"), d.join("servers"));
        put(bin.join("node"), "#!/bin/sh\necho v20.0.0\n"); put(bin.join("npm"), "#!/bin/sh\n[ $1 = install ] || exit 0\nmkdir -p \"$3/node_modules/.bin\"; echo x > \"$3/started\"; while [ ! -f \"$3/go-on\" ]; do sleep 0.05; done; echo x > \"$3/node_modules/.bin/yaml-language-server\"\n"); let path = format!("{}:/usr/bin:/bin", bin.display());
        let (d2, p2) = (dir.clone(), path.clone()); let t = std::thread::spawn(move || install(recipe("yaml").unwrap(), &d2, &p2, &std::sync::atomic::AtomicBool::new(false), &|_| {}).is_ok());
        let t0 = std::time::Instant::now(); while !dir.join("started").exists() { assert!(t0.elapsed().as_secs() < 20); std::thread::sleep(std::time::Duration::from_millis(5)); }
        let fake = Recipe { id: "fakes", group: "fakes", language: "Fake", label: "Fake", bins: &[("s", &[])], install: Install::Download(leak_asset(&d.join("s.zip"), &zip_of(&[("s", b"x")]), Pack::Zip, "s")), runtime: None, note: "" };
        let stop = std::sync::atomic::AtomicBool::new(false); let got = std::thread::scope(|s| { let h = s.spawn(|| install(&fake, &dir, &path, &stop, &|_| {})); for _ in 0..500 { if h.is_finished() { break } std::thread::sleep(std::time::Duration::from_millis(10)); } stop.store(true, std::sync::atomic::Ordering::Relaxed); h.join().unwrap() });
        std::fs::write(dir.join("go-on"), "").unwrap(); assert!(t.join().unwrap()); assert!(got.is_ok(), "it waited for the other one: {got:?}"); let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.18.2) A tool that writes much to its errors goes on: both of its outputs are read at once.
    #[test]
    fn a_setup_that_writes_many_errors_does_not_hang() {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)); let s2 = stop.clone(); std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_secs(8)); s2.store(true, std::sync::atomic::Ordering::Relaxed); });
        assert_eq!(run("/bin/sh", &["-c", "head -c 400000 /dev/zero | tr '\\0' x >&2; echo done"], &std::env::temp_dir(), &[("PATH", "/usr/bin:/bin".into())], &stop).as_deref(), Ok("done\n"));
    }
    /// (0.18.2) "Turn off here" is for every helper, Java's too.
    #[test]
    fn a_helper_turned_off_in_a_project_is_not_used_there() {
        let d = std::env::temp_dir().join(format!("tern-recipes-offhere-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); let (a, b) = (d.join("a"), d.join("b")); for x in [&a, &b] { std::fs::create_dir_all(x).unwrap(); std::fs::write(x.join("artisan"), "").unwrap(); } let s = |p: &PathBuf| p.to_string_lossy().to_string(); let look = |g: &str, p: &PathBuf| find_with(g, &s(p), "", &d.join("servers"), "/usr/bin:/bin").map_or_else(|e| e, |_| "found".into());
        for g in groups() { let id = engine_here(g).unwrap().id; let was = look(g, &a); assert!(!was.contains("turned off in this project"), "{g}: {was}"); installs::set_off(id, &s(&a), true).unwrap(); assert_eq!(look(g, &a), "not-needed: turned off in this project", "{g}"); assert_eq!(look(g, &b), was.replace(&s(&a), &s(&b)), "{g}: only there"); installs::set_off(id, &s(&a), false).unwrap(); }
        let _ = std::fs::remove_dir_all(&d);
    }
    /// A set-up two projects (or two members of a remote one) wait for stops only when the last of them stops waiting.
    #[test]
    fn cancelling_an_install_waits_for_the_last_waiter() {
        let d = std::env::temp_dir().join(format!("tern-recipes-waiters-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let (bin, dir) = (d.join("bin"), d.join("servers")); std::fs::create_dir_all(&bin).unwrap();
        use std::os::unix::fs::PermissionsExt;
        for (n, body) in [("node", "echo v20.0.0"), ("npm", "sleep 5")] { let p = bin.join(n); std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap(); std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        let path_env = format!("{}:/usr/bin:/bin", bin.to_string_lossy());
        assert!(install_start_in("svelte", dir.clone(), path_env.clone()).unwrap_err().contains("is not installed on this machine"), "not without the yes");
        installs::allow(&["svelte-ls", "css-ls"]).unwrap();
        assert_eq!(install_start_in("svelte", dir.clone(), path_env.clone()).unwrap().state, "running");
        assert_eq!(install_start_in("svelte", dir.clone(), path_env.clone()).unwrap().state, "running", "the second waits for the same one");
        install_cancel("svelte");
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert_eq!(install_state("svelte").state, "running", "the other project still waits for it");
        install_cancel("svelte");
        let t0 = std::time::Instant::now();
        while install_state("svelte").state == "running" && t0.elapsed().as_secs() < 4 { std::thread::sleep(std::time::Duration::from_millis(50)); }
        let s = install_state("svelte");
        assert_eq!((s.state.as_str(), s.error.as_deref()), ("failed", Some("Cancelled")), "stopped once no one waits");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// 0.9.1: the Kotlin LSP is set up by Tern: the standalone archive for this system, pinned with the
    /// release's own SHA-256 (a big download: offered), run with `--stdio` from where its archive unpacks, and given
    /// the project's JDK for importing Gradle / Maven projects (it brings its own Java to run).
    #[test]
    fn kotlin_lsp_is_set_up_by_tern() {
        let r = recipe("kt").unwrap();
        let Install::Download(assets) = r.install else { panic!("a download") };
        for (os, arch) in [("macos", "aarch64"), ("macos", "x86_64"), ("linux", "x86_64"), ("linux", "aarch64")] {
            let a = assets.iter().find(|a| a.os == os && a.arch == arch).unwrap_or_else(|| panic!("{os} {arch}"));
            assert!(a.url.starts_with("https://download.jetbrains.com/language-server/kotlin-server/271.3588.0/") && a.sha256.len() == 64 && a.bin == "kotlin-server-271.3588.0/bin/intellij-server", "{a:?}");
            assert_eq!(a.pack, if os == "macos" { Pack::Zip } else { Pack::TarGz }, "the .sit files are zip archives");
        }
        assert!(installs::part_of("kotlin-lsp").is_some_and(|p| p.size.contains("375 MB")), "its size is said");
        assert!(r.runtime.is_none() && runtime_of(r) == Some("jdk"));
        // set up: found where it unpacked, with --stdio, the project's JDK as JAVA_HOME
        let d = std::env::temp_dir().join(format!("tern-recipes-kt-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let (dir, jdk, proj) = (d.join("servers"), d.join("jdk21"), d.join("proj"));
        let b = dir.join("kt/kotlin-server-271.3588.0/bin/intellij-server"); std::fs::create_dir_all(b.parent().unwrap()).unwrap(); std::fs::write(&b, "").unwrap();
        std::fs::create_dir_all(jdk.join("bin")).unwrap(); std::fs::write(jdk.join("bin/java"), "").unwrap(); std::fs::create_dir_all(&proj).unwrap();
        let root = proj.to_string_lossy().to_string();
        assert!(find_with("kt", &root, "", &dir, "/usr/bin:/bin").unwrap_err().starts_with("not-installed"), "not complete yet: not an install");
        std::fs::write(dir.join("kt").join(COMPLETE), "").unwrap();
        let st = find_with("kt", &root, &jdk.to_string_lossy(), &dir, "/usr/bin:/bin").unwrap();
        assert_eq!((st.bin.clone(), st.args.clone()), (b.clone(), vec!["--stdio".to_string()]));
        assert!(st.env.contains(&("JAVA_HOME".into(), jdk.to_string_lossy().to_string())), "{:?}", st.env);
        let _ = std::fs::remove_dir_all(&d);
    }
    /// 0.9.1: the Vue and Laravel recipes match their packages: @vue/language-server 2.2.12 (the last 2.x; 3.x needs
    /// TypeScript's plugin in "hybrid mode") run in its own mode with the TypeScript library; Laravel LSP from Packagist (`laravel/lsp`, its program `laravel-lsp`, stdio, PHP 8.2).
    #[test]
    fn vue_and_laravel_recipes_match_their_packages() {
        let v = recipe("vue").unwrap();
        assert!(matches!(v.install, Install::Npm(p) if p.contains(&"@vue/language-server@2.2.12")), "{:?}", v.install);
        assert_eq!(v.bins, &[("vue-language-server", &["--stdio"][..])]);
        let l = recipe("laravel").unwrap();
        assert!(matches!(l.install, Install::Composer(p) if p.starts_with("laravel/lsp:")) && l.bins[0] == ("laravel-lsp", &[][..]) && l.runtime.unwrap().min == (8, 2));
        let d = std::env::temp_dir().join(format!("tern-recipes-vue-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let (dir, proj) = (d.join("servers"), d.join("proj")); std::fs::create_dir_all(dir.join("node_modules/.bin")).unwrap(); std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(dir.join("node_modules/.bin/vue-language-server"), "").unwrap();
        let st = find_with("vue", &proj.to_string_lossy(), "", &dir, "/usr/bin:/bin").unwrap();
        let init = st.init.unwrap();
        assert_eq!(init["vue"]["hybridMode"], false); assert_eq!(st.settings["typescript"]["updateImportsOnFileMove"]["enabled"], "never", "a move is asked about once"); assert_eq!(st.settings["typescript"]["inlayHints"]["parameterNames"]["enabled"], "literals");
        assert!(init["typescript"]["tsdk"].as_str().is_some_and(|t| t.ends_with("node_modules/typescript/lib")));
        let _ = std::fs::remove_dir_all(&d);
    }
    /// 0.9.1: a helper found on PATH (or in the project) is used only when its version fits: too old (or Vue's 3.x),
    /// Tern sets up its own and says why; one that fits, or whose version cannot be read, is used as it is.
    #[test]
    fn a_helper_on_path_is_checked_for_its_version() {
        let d = std::env::temp_dir().join(format!("tern-recipes-ver-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let (bin, dir, proj) = (d.join("bin"), d.join("servers"), d.join("proj"));
        for x in [&bin, &dir, &proj] { std::fs::create_dir_all(x).unwrap(); }
        use std::os::unix::fs::PermissionsExt;
        let script = |name: &str, out: &str| { let p = bin.join(name); std::fs::write(&p, format!("#!/bin/sh\necho '{out}'\n")).unwrap(); std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); };
        let path_env = format!("{}:/usr/bin:/bin", bin.to_string_lossy());
        let root = proj.to_string_lossy().to_string();
        script("intelephense", "1.8.2");
        let e = find_with("php", &root, "", &dir, &path_env).unwrap_err();
        assert!(e.starts_with("not-installed:PHPantom — Tern uses its own PHPantom: the Intelephense at ") && e.ends_with("is 1.8, older than 1.10"), "{e}");
        // Tern's own once set up: used, the note kept
        std::fs::create_dir_all(dir.join("node_modules/.bin")).unwrap(); std::fs::write(dir.join("node_modules/.bin/intelephense"), "").unwrap();
        let st = find_with("php", &root, "", &dir, &path_env).unwrap();
        assert_eq!(st.bin, dir.join("node_modules/.bin/intelephense"));
        std::fs::remove_file(dir.join("node_modules/.bin/intelephense")).unwrap();
        // a newer one on PATH: used as it is
        let b2 = d.join("bin2"); std::fs::create_dir_all(&b2).unwrap(); std::fs::write(b2.join("intelephense"), "#!/bin/sh\necho 1.12.6\n").unwrap(); std::fs::set_permissions(b2.join("intelephense"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let st = find_with("php", &root, "", &dir, &format!("{}:/usr/bin:/bin", b2.to_string_lossy())).unwrap();
        assert_eq!((st.bin.clone(), st.note.clone()), (b2.join("intelephense"), None));
        // Vue 3 is not the mode Tern runs: passed over
        script("vue-language-server", "3.4.1");
        assert!(find_with("vue", &root, "", &dir, &path_env).unwrap_err().contains("is 3.4; Tern uses version 2 of it"));
        // a version that cannot be read: used
        script("yaml-language-server", "no version here");
        assert!(find_with("yaml", &root, "", &dir, &path_env).is_ok());
        assert_eq!(version_fits(Path::new("/x/gopls"), Some("golang.org/x/tools/gopls v0.11.0")), Err("0.11, older than 0.12".into()));
        assert!(version_fits(Path::new("/x/clangd"), Some("Apple clangd version 17.0.0 (clang-1700.0.13.3)")).is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }
    /// 0.9.1: a zip's symbolic links are made as links (Kotlin LSP's Java has 221), never one leading outside the
    /// folder; a release file is checked and unpacked from disk, not read into memory whole.
    #[test]
    fn a_zip_keeps_its_links_inside_its_folder() {
        let d = std::env::temp_dir().join(format!("tern-recipes-links-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let mut buf = std::io::Cursor::new(vec![]);
        { let mut z = zip::ZipWriter::new(&mut buf); let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
          z.start_file("k/bin/real", o.unix_permissions(0o755)).unwrap(); std::io::Write::write_all(&mut z, b"#!/bin/sh\n").unwrap();
          z.add_symlink("k/bin/alias", "real", o).unwrap(); z.add_symlink("k/legal/LICENSE", "../bin/real", o).unwrap(); z.add_symlink("k/evil", "../../../etc/passwd", o).unwrap();
          z.finish().unwrap(); }
        let f = d.join("a.zip"); std::fs::write(&f, buf.into_inner()).unwrap();
        let out = d.join("out"); std::fs::create_dir_all(&out).unwrap();
        unzip(std::fs::File::open(&f).unwrap(), &out, &std::sync::atomic::AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read_link(out.join("k/bin/alias")).unwrap(), Path::new("real"));
        assert_eq!(std::fs::read_to_string(out.join("k/legal/LICENSE")).unwrap(), "#!/bin/sh\n");
        assert!(std::fs::symlink_metadata(out.join("k/evil")).is_err(), "a link out of the folder is not made");
        // (0.9.1 review) a link through another link: its text stays inside, where it leads does not
        let mut buf = std::io::Cursor::new(vec![]);
        { let mut z = zip::ZipWriter::new(&mut buf); let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
          z.add_symlink("k/d1", "..", o).unwrap(); z.add_symlink("k/z", "d1/..", o).unwrap();
          z.start_file("k/z/pwned", o.unix_permissions(0o644)).unwrap(); std::io::Write::write_all(&mut z, b"x").unwrap();
          z.finish().unwrap(); }
        let f2 = d.join("b.zip"); std::fs::write(&f2, buf.into_inner()).unwrap();
        let box_ = d.join("box"); let out2 = box_.join("out"); std::fs::create_dir_all(&out2).unwrap();
        unzip(std::fs::File::open(&f2).unwrap(), &out2, &std::sync::atomic::AtomicBool::new(false)).unwrap();
        assert!(!box_.join("pwned").exists() && !d.join("pwned").exists(), "nothing written outside through chained links");
        assert!(!std::fs::symlink_metadata(out2.join("k/z")).is_ok_and(|m| m.file_type().is_symlink()), "the link that leads out is removed (its file lands inside)");
        assert_eq!(std::fs::read_link(out2.join("k/d1")).unwrap(), Path::new(".."), "one that stays inside is kept");
        let sum = sha256_of(&f, &std::sync::atomic::AtomicBool::new(false)).unwrap();
        assert_eq!(sum, hex::encode(sha2::Sha256::digest(std::fs::read(&f).unwrap())));
        let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.9.1 review) A release file kept as it is (java-debug's jar, Pack::File) is installed checked, never made
    /// runnable; once Tern has java-debug, the Java helper (jdtls) is started with it as a bundle.
    #[test]
    fn jdtls_loads_java_debug_once_it_is_here() {
        let d = std::env::temp_dir().join(format!("tern-recipes-jdbg-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let (dir, jdk, proj) = (d.join("servers"), d.join("jdk"), d.join("proj"));
        for x in [&dir, &proj] { std::fs::create_dir_all(x).unwrap(); }
        let jar = b"PK fake jar";
        let assets = leak_asset(&d.join("plugin.jar"), jar, Pack::File, "com.microsoft.java.debug.plugin-9.9.9.jar");
        let fake = Recipe { id: "fakejd", group: "fakejd", language: "Java", label: "java-debug", bins: &[], install: Install::Download(assets), runtime: None, note: "" };
        let p = install(&fake, &dir, "/usr/bin:/bin", &std::sync::atomic::AtomicBool::new(false), &|_| {}).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), jar);
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o111, 0, "a jar is not made runnable");
        // jdtls: its launcher here, a JDK 21
        std::fs::create_dir_all(dir.join("java/plugins")).unwrap(); std::fs::write(dir.join("java/plugins/org.eclipse.equinox.launcher_1.7.0.jar"), "").unwrap(); std::fs::write(dir.join("java").join(COMPLETE), "").unwrap();
        std::fs::create_dir_all(jdk.join("bin")).unwrap(); std::fs::write(jdk.join("bin/java"), "#!/bin/sh\necho 'openjdk version \"21.0.2\" 2024-01-16' >&2\n").unwrap(); std::fs::set_permissions(jdk.join("bin/java"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let root = proj.to_string_lossy().to_string();
        let dbg = crate::core::dap_adapters::dir().join("java-debug");
        let _ = std::fs::remove_dir_all(&dbg);
        assert!(jdtls(&root, &dir, &jdk.to_string_lossy()).unwrap().init.is_none(), "no java-debug yet: no bundle");
        let real = crate::core::dap_adapters::adapter("java").unwrap();
        let Install::Download(ra) = real.recipe.install else { panic!() };
        std::fs::create_dir_all(&dbg).unwrap(); std::fs::write(dbg.join(ra[0].bin), jar).unwrap(); std::fs::write(dbg.join(COMPLETE), "").unwrap();
        let st = jdtls(&root, &dir, &jdk.to_string_lossy()).unwrap();
        assert_eq!(st.init.unwrap()["bundles"], json!([dbg.join(ra[0].bin).to_string_lossy()]), "java-debug is a bundle of jdtls");
        let _ = std::fs::remove_dir_all(&dbg); let _ = std::fs::remove_dir_all(&d);
    }
    /// 0.9.1: Cancel stops a set-up even while another project waits for it (closing a project only takes one waiter
    /// off).
    #[test]
    fn cancel_now_stops_a_setup_others_wait_for() {
        let d = std::env::temp_dir().join(format!("tern-recipes-cnow-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let (bin, dir) = (d.join("bin"), d.join("servers")); std::fs::create_dir_all(&bin).unwrap();
        use std::os::unix::fs::PermissionsExt;
        for (n, body) in [("node", "echo v20.0.0"), ("npm", "sleep 5")] { let p = bin.join(n); std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap(); std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        let path_env = format!("{}:/usr/bin:/bin", bin.to_string_lossy());
        installs::allow(&["css-ls"]).unwrap();
        install_start_in("css", dir.clone(), path_env.clone()).unwrap(); install_start_in("css", dir.clone(), path_env).unwrap();
        let t0 = std::time::Instant::now();
        install_cancel_now("css");
        while install_state("css").state == "running" && t0.elapsed().as_secs() < 4 { std::thread::sleep(std::time::Duration::from_millis(30)); }
        let s = install_state("css");
        assert_eq!((s.state.as_str(), s.error.as_deref()), ("failed", Some("Cancelled")));
        assert!(t0.elapsed() < std::time::Duration::from_secs(3));
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn memory_reads_as_people_say_it() {
        assert_eq!(mem_text(612 * 1024), "612 MB");
        assert_eq!(mem_text(1468006), "1.4 GB");
        assert!(rss_kb(std::process::id()).is_some_and(|k| k > 0));
    }
}

/// (0.9.8) A process's memory is read without `ps` on Linux (/proc), with `ps` on macOS.
#[cfg(test)]
mod rss_tests {
    #[test]
    fn this_processs_memory_is_read() { assert!(super::rss_kb(std::process::id()).is_some_and(|k| k > 0)); }
}
