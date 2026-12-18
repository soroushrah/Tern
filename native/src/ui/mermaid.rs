//! (0.11.4) Mermaid diagrams in the chat, drawn in Rust with merman (Mermaid 12.4.1 syntax, the renderer Zed uses):
//! no JavaScript and no hidden web view. The SVG is made safe for the native SVG renderer (resvg): labels are SVG
//! text, no HTML inside. Slow for a big diagram: run it off the window's thread.

/// Mermaid source → SVG, in Mermaid's own theme (dark or default) with the app's font.
pub fn render(code: &str, dark: bool) -> Result<String, String> {
    let cfg = merman::MermaidConfig::from_value(serde_json::json!({
        "theme": if dark { "dark" } else { "default" },
        "fontFamily": "Inter, system-ui, sans-serif",
        "securityLevel": "strict",
        "htmlLabels": false, "flowchart": { "htmlLabels": false }, "class": { "htmlLabels": false },
    }));
    let r = merman::Renderer::builder()
        .with_site_config(cfg)
        .with_svg_pipeline(merman::svg::SvgPipeline::resvg_safe())
        .with_svg_environment(merman::SvgEnvironment::deterministic())
        .build().map_err(|e| e.to_string())?;
    let out = r.render_svg(code).map_err(|e| e.to_string())?;
    Ok(out.svg().to_string())
}

#[cfg(test)]
mod tests {
    /// The kinds people ask Claude for, in both themes: each becomes an SVG the native renderer can draw, with its
    /// labels as text; a mistake says what is wrong instead of a picture.
    #[test]
    fn common_diagrams_become_svgs_the_app_can_draw() {
        let cases = [
            ("flowchart", "flowchart LR\n  A[Start] --> B{Is it?}\n  B -->|Yes| C[OK]\n  B -->|No| D[End]", "Start"),
            ("sequence", "sequenceDiagram\n  Alice->>Bob: Hello Bob\n  Bob-->>Alice: Hi Alice", "Alice"),
            ("class", "classDiagram\n  class Animal {\n    +String name\n    +eat()\n  }\n  Animal <|-- Duck", "Animal"),
            ("state", "stateDiagram-v2\n  [*] --> Still\n  Still --> Moving\n  Moving --> [*]", "Still"),
            ("er", "erDiagram\n  CUSTOMER ||--o{ ORDER : places", "CUSTOMER"),
            ("gantt", "gantt\n  title Plan\n  dateFormat YYYY-MM-DD\n  section A\n  Task one :a1, 2026-01-01, 3d", "Task one"),
            ("pie", "pie title Pets\n  \"Dogs\" : 386\n  \"Cats\" : 85", "Dogs"),
            ("mindmap", "mindmap\n  root((Tern))\n    Chat\n    Files", "Tern"),
        ];
        for dark in [true, false] {
            for (name, src, word) in cases {
                let t0 = std::time::Instant::now();
                let svg = super::render(src, dark).unwrap_or_else(|e| panic!("{name}: {e}"));
                assert!(t0.elapsed().as_secs_f32() < 2., "{name}: quick ({:?})", t0.elapsed());
                assert!(svg.starts_with("<svg") || svg.contains("<svg"), "{name}: an SVG");
                assert!(svg.contains(word), "{name}: its labels are text in the SVG");
                assert!(!svg.contains("<foreignObject"), "{name}: no HTML inside (the native renderer cannot draw it)");
                let tree = resvg_parse(&svg);
                assert!(tree, "{name}: the native SVG renderer reads it");
            }
        }
        assert!(super::render("flowchart LR\n  A -->", true).is_err() || super::render("not a diagram at all", true).is_err(), "a mistake is an error");
    }
    /// What the window does with it: usvg (resvg's reader, as in GPUI) reads it, and it has something to draw.
    fn resvg_parse(svg: &str) -> bool {
        let mut o = usvg::Options::default(); o.fontdb_mut().load_system_fonts();
        usvg::Tree::from_str(svg, &o).is_ok_and(|t| t.size().width() > 10. && t.root().has_children())
    }
}
