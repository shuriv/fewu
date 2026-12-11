//! Exhaustive file-type SVG icon and signature color resolver for the Obsidian File Web
//! and Structured Grid cards. Every language, config, document, media, and archive format
//! resolves to a real embedded 16x16 SVG icon under `icons/file_icons/`.

use gpui::Hsla;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileVisual {
    pub svg_path: &'static str,
    pub color: Hsla,
}

#[inline]
fn hsl(hue_degrees: f32, saturation: f32, dark_lightness: f32, light_lightness: f32, is_dark: bool) -> Hsla {
    Hsla {
        h: (hue_degrees % 360.0) / 360.0,
        s: saturation,
        l: if is_dark { dark_lightness } else { light_lightness },
        a: 1.0,
    }
}

/// Resolves the dedicated SVG asset path (`icons/file_icons/*.svg`) and signature language/media
/// color for any file name & extension. Never falls back to a blank dot.
pub fn resolve_file_visual(file_name: &str, extension: &str, is_dark: bool) -> FileVisual {
    let lower_name = file_name.to_ascii_lowercase();

    // 1. Exact/special filenames first (Dockerfile, Makefile, CMakeLists.txt, .gitignore, .env, etc.).
    if lower_name == "dockerfile"
        || lower_name.starts_with("dockerfile.")
        || lower_name == ".dockerignore"
        || lower_name.starts_with("docker-compose")
    {
        return FileVisual {
            svg_path: "icons/file_icons/docker.svg",
            color: hsl(201.0, 0.88, 0.62, 0.42, is_dark),
        };
    }
    if lower_name == "cmakelists.txt" {
        return FileVisual {
            svg_path: "icons/file_icons/cmake.svg",
            color: hsl(196.0, 0.82, 0.64, 0.42, is_dark),
        };
    }
    if lower_name == "makefile" || lower_name == "gnumakefile" || lower_name == "justfile" {
        return FileVisual {
            svg_path: "icons/file_icons/settings.svg",
            color: hsl(32.0, 0.80, 0.64, 0.44, is_dark),
        };
    }
    if lower_name == "gemfile" || lower_name == "rakefile" {
        return FileVisual {
            svg_path: "icons/file_icons/ruby.svg",
            color: hsl(352.0, 0.82, 0.62, 0.45, is_dark),
        };
    }
    if lower_name.starts_with(".git") {
        return FileVisual {
            svg_path: "icons/file_icons/git.svg",
            color: hsl(14.0, 0.86, 0.62, 0.46, is_dark),
        };
    }
    if lower_name == ".editorconfig" {
        return FileVisual {
            svg_path: "icons/file_icons/editorconfig.svg",
            color: hsl(210.0, 0.25, 0.72, 0.42, is_dark),
        };
    }
    if lower_name.starts_with(".eslint") || lower_name.starts_with("eslint.config.") {
        return FileVisual {
            svg_path: "icons/file_icons/eslint.svg",
            color: hsl(245.0, 0.76, 0.68, 0.48, is_dark),
        };
    }
    if lower_name.starts_with(".prettier") || lower_name.starts_with("prettier.config.") {
        return FileVisual {
            svg_path: "icons/file_icons/prettier.svg",
            color: hsl(330.0, 0.78, 0.68, 0.48, is_dark),
        };
    }
    if lower_name == ".env" || lower_name.starts_with(".env.") {
        return FileVisual {
            svg_path: "icons/file_icons/env.svg",
            color: hsl(46.0, 0.88, 0.62, 0.40, is_dark),
        };
    }
    if lower_name == "bunfig.toml" || lower_name == "bun.lock" {
        return FileVisual {
            svg_path: "icons/file_icons/bun.svg",
            color: hsl(38.0, 0.75, 0.76, 0.44, is_dark),
        };
    }
    if lower_name == "license" || lower_name == "authors" || lower_name == "changelog" {
        return FileVisual {
            svg_path: "icons/file_icons/text.svg",
            color: hsl(215.0, 0.22, 0.76, 0.40, is_dark),
        };
    }

    // 2. Extension-based lookup covering every language, config, doc, image, vector, audio, video, archive, and font.
    let ext = extension.to_ascii_lowercase();
    match ext.as_str() {
        // Systems & compiled languages
        "rs" => FileVisual {
            svg_path: "icons/file_icons/rust.svg",
            color: hsl(22.0, 0.90, 0.62, 0.44, is_dark),
        },
        "cpp" | "cc" | "cxx" | "inl" | "ipp" => FileVisual {
            svg_path: "icons/file_icons/cpp.svg",
            color: hsl(214.0, 0.88, 0.64, 0.44, is_dark),
        },
        "hpp" | "hh" | "hxx" => FileVisual {
            svg_path: "icons/file_icons/cpp.svg",
            color: hsl(265.0, 0.78, 0.72, 0.48, is_dark),
        },
        "c" => FileVisual {
            svg_path: "icons/file_icons/c.svg",
            color: hsl(208.0, 0.82, 0.66, 0.44, is_dark),
        },
        "h" => FileVisual {
            svg_path: "icons/file_icons/c.svg",
            color: hsl(258.0, 0.72, 0.72, 0.48, is_dark),
        },
        "cs" | "csx" | "csproj" | "sln" => FileVisual {
            svg_path: "icons/file_icons/csharp.svg",
            color: hsl(274.0, 0.80, 0.68, 0.46, is_dark),
        },
        "fs" | "fsi" | "fsx" => FileVisual {
            svg_path: "icons/file_icons/fsharp.svg",
            color: hsl(198.0, 0.86, 0.62, 0.42, is_dark),
        },
        "go" => FileVisual {
            svg_path: "icons/file_icons/go.svg",
            color: hsl(191.0, 0.88, 0.58, 0.38, is_dark),
        },
        "zig" => FileVisual {
            svg_path: "icons/file_icons/zig.svg",
            color: hsl(38.0, 0.92, 0.58, 0.42, is_dark),
        },
        "java" => FileVisual {
            svg_path: "icons/file_icons/java.svg",
            color: hsl(18.0, 0.86, 0.60, 0.44, is_dark),
        },
        "kt" | "kts" => FileVisual {
            svg_path: "icons/file_icons/kotlin.svg",
            color: hsl(268.0, 0.84, 0.68, 0.48, is_dark),
        },
        "swift" => FileVisual {
            svg_path: "icons/file_icons/swift.svg",
            color: hsl(14.0, 0.92, 0.62, 0.46, is_dark),
        },
        "scala" | "sc" => FileVisual {
            svg_path: "icons/file_icons/scala.svg",
            color: hsl(355.0, 0.84, 0.64, 0.46, is_dark),
        },
        "dart" => FileVisual {
            svg_path: "icons/file_icons/dart.svg",
            color: hsl(199.0, 0.88, 0.60, 0.40, is_dark),
        },
        "nim" => FileVisual {
            svg_path: "icons/file_icons/nim.svg",
            color: hsl(48.0, 0.90, 0.60, 0.40, is_dark),
        },
        "odin" => FileVisual {
            svg_path: "icons/file_icons/odin.svg",
            color: hsl(216.0, 0.82, 0.64, 0.44, is_dark),
        },
        "v" => FileVisual {
            svg_path: "icons/file_icons/v.svg",
            color: hsl(204.0, 0.78, 0.64, 0.44, is_dark),
        },
        "wasm" | "wat" => FileVisual {
            svg_path: "icons/file_icons/wasm.svg",
            color: hsl(244.0, 0.82, 0.68, 0.48, is_dark),
        },

        // Web, scripting & functional languages
        "ts" | "mts" | "cts" => FileVisual {
            svg_path: "icons/file_icons/typescript.svg",
            color: hsl(208.0, 0.86, 0.62, 0.44, is_dark),
        },
        "tsx" | "jsx" => FileVisual {
            svg_path: "icons/file_icons/react.svg",
            color: hsl(192.0, 0.92, 0.62, 0.38, is_dark),
        },
        "js" | "mjs" | "cjs" => FileVisual {
            svg_path: "icons/file_icons/javascript.svg",
            color: hsl(49.0, 0.94, 0.60, 0.38, is_dark),
        },
        "py" | "pyi" | "pyw" => FileVisual {
            svg_path: "icons/file_icons/python.svg",
            color: hsl(46.0, 0.88, 0.60, 0.40, is_dark),
        },
        "ipynb" => FileVisual {
            svg_path: "icons/file_icons/jupyter.svg",
            color: hsl(24.0, 0.90, 0.60, 0.44, is_dark),
        },
        "rb" | "rake" | "gemspec" => FileVisual {
            svg_path: "icons/file_icons/ruby.svg",
            color: hsl(352.0, 0.84, 0.62, 0.45, is_dark),
        },
        "php" | "phtml" => FileVisual {
            svg_path: "icons/file_icons/php.svg",
            color: hsl(234.0, 0.76, 0.70, 0.48, is_dark),
        },
        "lua" => FileVisual {
            svg_path: "icons/file_icons/lua.svg",
            color: hsl(214.0, 0.84, 0.66, 0.44, is_dark),
        },
        "luau" => FileVisual {
            svg_path: "icons/file_icons/luau.svg",
            color: hsl(204.0, 0.88, 0.64, 0.44, is_dark),
        },
        "ex" | "exs" => FileVisual {
            svg_path: "icons/file_icons/elixir.svg",
            color: hsl(278.0, 0.76, 0.68, 0.46, is_dark),
        },
        "erl" | "hrl" => FileVisual {
            svg_path: "icons/file_icons/erlang.svg",
            color: hsl(346.0, 0.78, 0.62, 0.44, is_dark),
        },
        "hs" | "lhs" => FileVisual {
            svg_path: "icons/file_icons/haskell.svg",
            color: hsl(256.0, 0.74, 0.70, 0.48, is_dark),
        },
        "ml" | "mli" => FileVisual {
            svg_path: "icons/file_icons/ocaml.svg",
            color: hsl(28.0, 0.88, 0.62, 0.44, is_dark),
        },
        "jl" => FileVisual {
            svg_path: "icons/file_icons/julia.svg",
            color: hsl(142.0, 0.72, 0.58, 0.38, is_dark),
        },
        "r" | "rmd" => FileVisual {
            svg_path: "icons/file_icons/r.svg",
            color: hsl(212.0, 0.78, 0.66, 0.44, is_dark),
        },
        "elm" => FileVisual {
            svg_path: "icons/file_icons/elm.svg",
            color: hsl(194.0, 0.84, 0.60, 0.40, is_dark),
        },
        "gleam" => FileVisual {
            svg_path: "icons/file_icons/gleam.svg",
            color: hsl(328.0, 0.86, 0.72, 0.48, is_dark),
        },
        "cairo" => FileVisual {
            svg_path: "icons/file_icons/cairo.svg",
            color: hsl(18.0, 0.82, 0.64, 0.44, is_dark),
        },
        "coffee" => FileVisual {
            svg_path: "icons/file_icons/coffeescript.svg",
            color: hsl(32.0, 0.64, 0.62, 0.42, is_dark),
        },
        "roc" => FileVisual {
            svg_path: "icons/file_icons/roc.svg",
            color: hsl(264.0, 0.80, 0.68, 0.48, is_dark),
        },
        "vy" => FileVisual {
            svg_path: "icons/file_icons/vyper.svg",
            color: hsl(168.0, 0.72, 0.58, 0.38, is_dark),
        },
        "tcl" => FileVisual {
            svg_path: "icons/file_icons/tcl.svg",
            color: hsl(358.0, 0.78, 0.64, 0.46, is_dark),
        },

        // Frontend & shaders
        "html" | "htm" => FileVisual {
            svg_path: "icons/file_icons/html.svg",
            color: hsl(16.0, 0.90, 0.60, 0.46, is_dark),
        },
        "css" => FileVisual {
            svg_path: "icons/file_icons/css.svg",
            color: hsl(204.0, 0.88, 0.62, 0.44, is_dark),
        },
        "scss" | "sass" | "less" => FileVisual {
            svg_path: "icons/file_icons/sass.svg",
            color: hsl(330.0, 0.82, 0.68, 0.48, is_dark),
        },
        "vue" => FileVisual {
            svg_path: "icons/file_icons/vue.svg",
            color: hsl(153.0, 0.74, 0.54, 0.36, is_dark),
        },
        "svelte" => FileVisual {
            svg_path: "icons/file_icons/svelte.svg",
            color: hsl(14.0, 0.94, 0.60, 0.46, is_dark),
        },
        "astro" => FileVisual {
            svg_path: "icons/file_icons/astro.svg",
            color: hsl(284.0, 0.82, 0.68, 0.48, is_dark),
        },
        "wgsl" | "glsl" | "hlsl" | "vert" | "frag" => FileVisual {
            svg_path: "icons/file_icons/wgsl.svg",
            color: hsl(274.0, 0.78, 0.70, 0.48, is_dark),
        },
        "metal" => FileVisual {
            svg_path: "icons/file_icons/metal.svg",
            color: hsl(210.0, 0.28, 0.74, 0.42, is_dark),
        },

        // Databases, schemas & shells
        "sql" | "sqlite" | "db" | "psql" => FileVisual {
            svg_path: "icons/file_icons/database.svg",
            color: hsl(188.0, 0.86, 0.56, 0.36, is_dark),
        },
        "surql" => FileVisual {
            svg_path: "icons/file_icons/surrealql.svg",
            color: hsl(328.0, 0.86, 0.66, 0.46, is_dark),
        },
        "graphql" | "gql" => FileVisual {
            svg_path: "icons/file_icons/graphql.svg",
            color: hsl(324.0, 0.86, 0.64, 0.46, is_dark),
        },
        "prisma" => FileVisual {
            svg_path: "icons/file_icons/prisma.svg",
            color: hsl(172.0, 0.78, 0.56, 0.36, is_dark),
        },
        "proto" => FileVisual {
            svg_path: "icons/file_icons/proto.svg",
            color: hsl(174.0, 0.78, 0.56, 0.36, is_dark),
        },
        "sh" | "bash" | "zsh" | "fish" | "ksh" => FileVisual {
            svg_path: "icons/file_icons/terminal.svg",
            color: hsl(88.0, 0.74, 0.60, 0.38, is_dark),
        },
        "ps1" | "psm1" | "psd1" | "bat" | "cmd" => FileVisual {
            svg_path: "icons/file_icons/powershell.svg",
            color: hsl(204.0, 0.88, 0.64, 0.42, is_dark),
        },

        // Structured data, config & infra
        "yaml" | "yml" => FileVisual {
            svg_path: "icons/file_icons/yaml.svg",
            color: hsl(346.0, 0.84, 0.64, 0.46, is_dark),
        },
        "json" | "jsonc" | "json5" | "jsonl" | "geojson" => FileVisual {
            svg_path: "icons/file_icons/json.svg",
            color: hsl(46.0, 0.92, 0.60, 0.38, is_dark),
        },
        "toml" => FileVisual {
            svg_path: "icons/file_icons/toml.svg",
            color: hsl(26.0, 0.82, 0.64, 0.44, is_dark),
        },
        "xml" | "xaml" | "plist" | "xsd" | "xsl" => FileVisual {
            svg_path: "icons/file_icons/xml.svg",
            color: hsl(34.0, 0.88, 0.62, 0.42, is_dark),
        },
        "kdl" => FileVisual {
            svg_path: "icons/file_icons/kdl.svg",
            color: hsl(338.0, 0.78, 0.66, 0.46, is_dark),
        },
        "tf" | "tfvars" => FileVisual {
            svg_path: "icons/file_icons/terraform.svg",
            color: hsl(262.0, 0.82, 0.68, 0.48, is_dark),
        },
        "hcl" => FileVisual {
            svg_path: "icons/file_icons/hcl.svg",
            color: hsl(252.0, 0.76, 0.68, 0.48, is_dark),
        },
        "nix" => FileVisual {
            svg_path: "icons/file_icons/nix.svg",
            color: hsl(208.0, 0.82, 0.66, 0.44, is_dark),
        },
        "cmake" => FileVisual {
            svg_path: "icons/file_icons/cmake.svg",
            color: hsl(196.0, 0.82, 0.64, 0.42, is_dark),
        },
        "dockerfile" => FileVisual {
            svg_path: "icons/file_icons/docker.svg",
            color: hsl(201.0, 0.88, 0.62, 0.42, is_dark),
        },
        "env" | "ini" | "cfg" | "conf" | "properties" => FileVisual {
            svg_path: "icons/file_icons/env.svg",
            color: hsl(44.0, 0.82, 0.62, 0.40, is_dark),
        },
        "diff" | "patch" => FileVisual {
            svg_path: "icons/file_icons/diff.svg",
            color: hsl(168.0, 0.74, 0.56, 0.36, is_dark),
        },
        "lock" => FileVisual {
            svg_path: "icons/file_icons/lock.svg",
            color: hsl(40.0, 0.58, 0.60, 0.40, is_dark),
        },

        // Documents, office & prose
        "md" | "mdx" | "markdown" => FileVisual {
            svg_path: "icons/file_icons/markdown.svg",
            color: hsl(206.0, 0.82, 0.68, 0.44, is_dark),
        },
        "txt" | "rtf" | "log" => FileVisual {
            svg_path: "icons/file_icons/text.svg",
            color: hsl(214.0, 0.20, 0.76, 0.40, is_dark),
        },
        "pdf" => FileVisual {
            svg_path: "icons/file_icons/pdf.svg",
            color: hsl(0.0, 0.86, 0.64, 0.46, is_dark),
        },
        "doc" | "docx" | "odt" | "pages" => FileVisual {
            svg_path: "icons/file_icons/docx.svg",
            color: hsl(217.0, 0.88, 0.64, 0.44, is_dark),
        },
        "xls" | "xlsx" | "csv" | "tsv" | "ods" | "parquet" => FileVisual {
            svg_path: "icons/file_icons/spreadsheet.svg",
            color: hsl(142.0, 0.76, 0.54, 0.36, is_dark),
        },
        "ppt" | "pptx" | "odp" | "key" => FileVisual {
            svg_path: "icons/file_icons/slides.svg",
            color: hsl(20.0, 0.90, 0.62, 0.46, is_dark),
        },
        "tex" | "rst" | "adoc" | "epub" => FileVisual {
            svg_path: "icons/file_icons/book.svg",
            color: hsl(164.0, 0.66, 0.58, 0.38, is_dark),
        },

        // Vector & raster images (distinct hues per image format + dedicated SVG vector icon)
        "svg" => FileVisual {
            svg_path: "icons/file_icons/svg.svg",
            color: hsl(42.0, 0.92, 0.62, 0.42, is_dark),
        },
        "png" => FileVisual {
            svg_path: "icons/file_icons/image.svg",
            color: hsl(196.0, 0.86, 0.64, 0.42, is_dark),
        },
        "jpg" | "jpeg" => FileVisual {
            svg_path: "icons/file_icons/image.svg",
            color: hsl(34.0, 0.90, 0.62, 0.44, is_dark),
        },
        "webp" => FileVisual {
            svg_path: "icons/file_icons/image.svg",
            color: hsl(156.0, 0.78, 0.56, 0.36, is_dark),
        },
        "gif" => FileVisual {
            svg_path: "icons/file_icons/image.svg",
            color: hsl(288.0, 0.80, 0.70, 0.48, is_dark),
        },
        "bmp" | "ico" | "tiff" | "tif" | "avif" | "psd" | "heic" => FileVisual {
            svg_path: "icons/file_icons/image.svg",
            color: hsl(178.0, 0.76, 0.60, 0.38, is_dark),
        },

        // Audio & video
        "mp3" | "wav" | "ogg" | "flac" | "aac" | "m4a" | "opus" | "wma" | "mid" | "midi" => {
            FileVisual {
                svg_path: "icons/file_icons/audio.svg",
                color: hsl(344.0, 0.86, 0.66, 0.46, is_dark),
            }
        }
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "flv" | "m4v" => FileVisual {
            svg_path: "icons/file_icons/video.svg",
            color: hsl(266.0, 0.84, 0.70, 0.48, is_dark),
        },

        // Archives & fonts
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "zst" => FileVisual {
            svg_path: "icons/file_icons/archive.svg",
            color: hsl(36.0, 0.78, 0.60, 0.40, is_dark),
        },
        "ttf" | "otf" | "woff" | "woff2" | "eot" => FileVisual {
            svg_path: "icons/file_icons/font.svg",
            color: hsl(340.0, 0.72, 0.66, 0.46, is_dark),
        },

        // Fallback for any uncommon custom extension: crisp code icon tinted deterministically.
        _ => {
            let mut hash: u32 = 2166136261;
            for byte in ext.as_bytes() {
                hash ^= u32::from(*byte);
                hash = hash.wrapping_mul(16777619);
            }
            let hue = (hash % 360) as f32;
            FileVisual {
                svg_path: "icons/file_icons/code.svg",
                color: hsl(hue, 0.62, 0.66, 0.44, is_dark),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_every_resolved_svg_icon_exists_on_disk() {
        let assets_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let samples = [
            ("main.rs", "rs"),
            ("app.ts", "ts"),
            ("App.tsx", "tsx"),
            ("index.js", "js"),
            ("script.py", "py"),
            ("server.rb", "rb"),
            ("engine.cpp", "cpp"),
            ("engine.hpp", "hpp"),
            ("driver.c", "c"),
            ("driver.h", "h"),
            ("Program.cs", "cs"),
            ("Program.fs", "fs"),
            ("main.go", "go"),
            ("Main.java", "java"),
            ("App.kt", "kt"),
            ("App.swift", "swift"),
            ("index.php", "php"),
            ("init.lua", "lua"),
            ("game.luau", "luau"),
            ("build.zig", "zig"),
            ("main.dart", "dart"),
            ("mix.exs", "exs"),
            ("app.erl", "erl"),
            ("Main.hs", "hs"),
            ("lib.ml", "ml"),
            ("Main.scala", "scala"),
            ("model.jl", "jl"),
            ("stats.r", "r"),
            ("tool.nim", "nim"),
            ("core.odin", "odin"),
            ("app.v", "v"),
            ("mod.wasm", "wasm"),
            ("index.html", "html"),
            ("style.css", "css"),
            ("theme.scss", "scss"),
            ("App.vue", "vue"),
            ("App.svelte", "svelte"),
            ("Page.astro", "astro"),
            ("shader.wgsl", "wgsl"),
            ("shader.metal", "metal"),
            ("schema.sql", "sql"),
            ("query.graphql", "graphql"),
            ("schema.prisma", "prisma"),
            ("api.proto", "proto"),
            ("deploy.sh", "sh"),
            ("setup.ps1", "ps1"),
            ("config.yaml", "yaml"),
            ("package.json", "json"),
            ("Cargo.toml", "toml"),
            ("layout.xml", "xml"),
            ("flake.nix", "nix"),
            ("main.tf", "tf"),
            ("CMakeLists.txt", "txt"),
            ("Dockerfile", ""),
            (".gitignore", ""),
            (".env", ""),
            ("README.md", "md"),
            ("notes.txt", "txt"),
            ("manual.pdf", "pdf"),
            ("report.docx", "docx"),
            ("sheet.xlsx", "xlsx"),
            ("data.csv", "csv"),
            ("deck.pptx", "pptx"),
            ("logo.svg", "svg"),
            ("photo.jpg", "jpg"),
            ("photo.jpeg", "jpeg"),
            ("hero.png", "png"),
            ("banner.webp", "webp"),
            ("anim.gif", "gif"),
            ("song.mp3", "mp3"),
            ("clip.mp4", "mp4"),
            ("bundle.zip", "zip"),
            ("font.woff2", "woff2"),
            ("custom.xyz", "xyz"),
        ];

        for (name, ext) in samples {
            let visual = resolve_file_visual(name, ext, true);
            let full_path = assets_root.join(visual.svg_path);
            assert!(
                full_path.exists(),
                "Missing SVG icon for ({name}, {ext}): {full_path:?}"
            );
        }
    }
}
