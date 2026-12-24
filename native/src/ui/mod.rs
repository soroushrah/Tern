pub mod kit;
pub mod picture;
pub mod pics;
pub mod shell;
// (0.18.1) the window in parts: each keeps its drawing until it changes
pub mod parts;
pub mod netui;
pub mod projui;
pub mod toolsui;
pub mod acctui;
pub mod teamui;
pub mod dropdown;
pub mod mermaid;
pub mod tree;
pub mod editor;
pub mod ctheme;
pub mod chat;
pub mod review;
pub mod gitgutter;
pub mod snippetsui;
pub mod terminal;
pub mod termclose;
pub mod projclose;
pub mod termsurface;
pub mod overlays;
pub mod search;
pub mod lspui;
pub mod langui;
pub mod pkgui;
pub mod actions;
pub mod keys;
pub mod web;
pub mod choice;
pub mod update;
pub mod health;
pub mod claudeup;
pub mod remote;
pub mod db;
pub mod dbcomplete;
pub mod dbkinds;
pub mod docker;
pub mod files; pub mod drops;
pub mod terntools;
pub mod team;
pub mod automations;
pub mod agents;
pub mod agentsnow;
pub mod agents2;
pub mod agenttools;
pub mod webpanel;
pub mod fswatch;
pub mod bigview;
pub mod viewer;
pub mod downloads;
pub mod dragout;
pub mod treereload;
pub mod thismac;
// (0.13.0) opening projects from anywhere, recent projects, Open Folder with "Where"
pub mod recentui;
pub mod varsui;
pub mod editx;
pub mod edits;
pub mod suggestui;
pub mod paramsui;
pub mod semui;
pub mod gotoui;
pub mod codeacts;
pub mod installui;
pub mod saysui;
pub mod wins;
pub mod desk;
pub mod drag;
// (0.14.2) a tab being sorted: lifted under the pointer, the others sliding aside
pub mod tablift;
// (0.9.1) the Debug panel, breakpoints in the gutter, debug keys
pub mod debugui;
// (0.9.1) the ▶ of Go, Rust and Python tests and programs in the gutter, organize imports on save
pub mod runui;
pub mod taskform;
// (0.9.1) the quick fixes of a file's other language helpers (Ruff next to basedpyright)
pub mod langextra;
// (0.18.0) opening links and paths, one way for the whole app
pub mod opener;
// (0.18.0) a Markdown file's Code / Split / Preview
pub mod findbar;
pub mod mdview;
// (0.18.1) developer only: what Tern costs while something runs (scripts/measure-redraw.sh)
#[cfg(feature = "measure")] pub mod measure;
