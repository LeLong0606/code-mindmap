use std::path::Path;
use tree_sitter::{Language, Node, Parser};

use crate::graph::{SymbolKind, SymbolNode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupportedLang {
    TypeScript,
    Tsx,
    JavaScript,
    Rust,
    Python,
    Java,
    CSharp,
    Php,
    C,
    Cpp,
    Go,
}

impl SupportedLang {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TypeScript => "typescript",
            Self::Tsx => "tsx",
            Self::JavaScript => "javascript",
            Self::Rust => "rust",
            Self::Python => "python",
            Self::Java => "java",
            Self::CSharp => "csharp",
            Self::Php => "php",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::Go => "go",
        }
    }

    pub fn ts_language(self) -> Language {
        match self {
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Self::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Self::Rust => tree_sitter_rust::LANGUAGE.into(),
            Self::Python => tree_sitter_python::LANGUAGE.into(),
            Self::Java => tree_sitter_java::LANGUAGE.into(),
            Self::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
            Self::Php => tree_sitter_php::LANGUAGE_PHP.into(),
            Self::C => tree_sitter_c::LANGUAGE.into(),
            Self::Cpp => tree_sitter_cpp::LANGUAGE.into(),
            Self::Go => tree_sitter_go::LANGUAGE.into(),
        }
    }
}

pub fn detect_language(path: &Path) -> Option<SupportedLang> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "ts" | "mts" | "cts" => Some(SupportedLang::TypeScript),
        "tsx" => Some(SupportedLang::Tsx),
        "js" | "jsx" | "mjs" | "cjs" => Some(SupportedLang::JavaScript),
        "rs" => Some(SupportedLang::Rust),
        "py" | "pyi" => Some(SupportedLang::Python),
        "java" => Some(SupportedLang::Java),
        "cs" => Some(SupportedLang::CSharp),
        "php" | "phtml" => Some(SupportedLang::Php),
        "c" | "h" => Some(SupportedLang::C),
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Some(SupportedLang::Cpp),
        "go" => Some(SupportedLang::Go),
        _ => None,
    }
}

#[derive(Debug, Default)]
pub struct ParsedFile {
    pub symbols: Vec<SymbolNode>,
    pub raw_imports: Vec<String>,
}

#[allow(dead_code)]
pub fn parse_file_ast(lang: SupportedLang, source: &str) -> ParsedFile {
    let mut parser = Parser::new();
    parse_file_ast_with_parser(&mut parser, lang, source)
}

pub fn parse_file_ast_with_parser(
    parser: &mut Parser,
    lang: SupportedLang,
    source: &str,
) -> ParsedFile {
    if parser.set_language(&lang.ts_language()).is_err() {
        return ParsedFile::default();
    }
    let Some(tree) = parser.parse(source, None) else {
        return ParsedFile::default();
    };
    let mut out = ParsedFile::default();
    walk_node(tree.root_node(), source.as_bytes(), lang, &mut out);
    out
}

fn node_text<'a>(node: Node, src: &'a [u8]) -> &'a str {
    node.utf8_text(src).unwrap_or("")
}

fn first_identifier(node: Node, src: &[u8]) -> Option<String> {
    if let Some(name_node) = node.child_by_field_name("name") {
        let t = node_text(name_node, src).trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    if let Some(type_node) = node.child_by_field_name("type") {
        let t = node_text(type_node, src).trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        let k = child.kind();
        if matches!(
            k,
            "identifier" | "type_identifier" | "property_identifier" | "name"
        ) {
            let t = node_text(child, src).trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    None
}

fn extract_string_literals(node: Node, src: &[u8], out: &mut Vec<String>) {
    let k = node.kind();
    if matches!(
        k,
        "string_fragment" | "string_content" | "system_lib_string"
    ) {
        let t = node_text(node, src)
            .trim()
            .trim_matches(|c| c == '"' || c == '\'' || c == '<' || c == '>');
        if !t.is_empty() {
            out.push(t.to_string());
        }
        return;
    }
    if k == "string" || k == "string_literal" || k == "interpreted_string_literal" {
        let raw = node_text(node, src).trim();
        let trimmed = raw.trim_matches(|c| c == '"' || c == '\'' || c == '`');
        if !trimmed.is_empty() {
            out.push(trimmed.to_string());
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        extract_string_literals(child, src, out);
    }
}

fn walk_node(node: Node, src: &[u8], lang: SupportedLang, out: &mut ParsedFile) {
    let kind = node.kind();
    let line_start = node.start_position().row + 1;
    let line_end = node.end_position().row + 1;

    // 1. Symbol definitions
    let sym_kind = match kind {
        "class_declaration" | "class_definition" | "class_specifier" => Some(SymbolKind::Class),
        "struct_item" | "struct_declaration" | "struct_specifier" => Some(SymbolKind::Struct),
        "interface_declaration" | "trait_item" => Some(SymbolKind::Interface),
        "enum_item" | "enum_declaration" | "enum_specifier" => Some(SymbolKind::Enum),
        "function_declaration"
        | "function_definition"
        | "function_item"
        | "arrow_function" => Some(SymbolKind::Function),
        "method_declaration" | "method_definition" => Some(SymbolKind::Method),
        "mod_item" => Some(SymbolKind::Module),
        _ => None,
    };

    if let Some(sk) = sym_kind {
        if let Some(name) = first_identifier(node, src) {
            if kind == "mod_item" {
                out.raw_imports.push(name.clone());
            }
            if out.symbols.len() < 128 {
                out.symbols.push(SymbolNode {
                    name,
                    kind: sk,
                    line_start,
                    line_end,
                });
            }
        } else if kind == "impl_item" {
            if let Some(name) = first_identifier(node, src) {
                out.symbols.push(SymbolNode {
                    name,
                    kind: SymbolKind::Struct,
                    line_start,
                    line_end,
                });
            }
        }
    }

    // 2. Import / dependency statements
    match kind {
        "import_statement"
        | "import_declaration"
        | "preproc_include"
        | "import_spec" => {
            extract_string_literals(node, src, &mut out.raw_imports);
            if matches!(lang, SupportedLang::Java | SupportedLang::Python) {
                let txt = node_text(node, src);
                if let Some(cleaned) = clean_dotted_import(txt) {
                    out.raw_imports.push(cleaned);
                }
            }
            return;
        }
        "export_statement" => {
            if node_text(node, src).contains(" from ") {
                extract_string_literals(node, src, &mut out.raw_imports);
            }
            // Fall through to walk exported class/function/interface declarations!
        }
        "import_from_statement" => {
            let txt = node_text(node, src);
            if let Some(cleaned) = clean_python_from_import(txt) {
                out.raw_imports.push(cleaned);
            }
            return;
        }
        "use_declaration" => {
            let txt = node_text(node, src);
            expand_rust_use(txt, &mut out.raw_imports);
            return;
        }
        "using_directive" | "namespace_use_declaration" => {
            let txt = node_text(node, src)
                .trim_start_matches("using ")
                .trim_start_matches("use ")
                .trim_end_matches(';')
                .trim();
            if !txt.is_empty() {
                out.raw_imports.push(txt.to_string());
            }
            return;
        }
        "call_expression" if matches!(lang, SupportedLang::JavaScript | SupportedLang::TypeScript | SupportedLang::Tsx) => {
            let txt = node_text(node, src);
            if txt.starts_with("require(") || txt.starts_with("import(") {
                extract_string_literals(node, src, &mut out.raw_imports);
            }
        }
        _ => {}
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_node(child, src, lang, out);
    }
}

fn clean_dotted_import(stmt: &str) -> Option<String> {
    let s = stmt
        .trim()
        .trim_start_matches("import ")
        .trim_start_matches("static ")
        .trim_end_matches(';')
        .trim();
    let first = s.split(',').next()?.trim();
    let ident = first.split_whitespace().next()?.trim();
    if ident.is_empty() {
        None
    } else {
        Some(ident.to_string())
    }
}

fn clean_python_from_import(stmt: &str) -> Option<String> {
    let s = stmt.trim().strip_prefix("from ")?;
    let mod_part = s.split(" import ").next()?.trim();
    if mod_part.is_empty() {
        None
    } else {
        Some(mod_part.to_string())
    }
}

fn expand_rust_use(stmt: &str, out: &mut Vec<String>) {
    let mut s = stmt.trim();
    if let Some(rest) = s.strip_prefix("pub") {
        let rest = rest.trim_start();
        if rest.starts_with('(') {
            if let Some(close) = rest.find(')') {
                s = rest[close + 1..].trim_start();
            }
        } else if s.starts_with("pub ") || s.starts_with("pub\t") {
            s = rest;
        }
    }
    s = s.trim_start_matches("use").trim();
    s = s.trim_end_matches(';').trim();
    if s.is_empty() {
        return;
    }
    expand_rust_use_expr("", s, out);
}

fn expand_rust_use_expr(prefix: &str, expr: &str, out: &mut Vec<String>) {
    let expr = expr.trim();
    if expr.is_empty() {
        return;
    }
    if let Some(open_idx) = expr.find('{') {
        if let Some(close_rel) = expr[open_idx..].rfind('}') {
            let close_idx = open_idx + close_rel;
            let head = expr[..open_idx].trim().trim_end_matches("::");
            let inner = &expr[open_idx + 1..close_idx];
            let next_prefix = match (prefix.is_empty(), head.is_empty()) {
                (true, true) => String::new(),
                (true, false) => head.to_string(),
                (false, true) => prefix.to_string(),
                (false, false) => format!("{prefix}::{head}"),
            };
            for part in split_top_level_commas(inner) {
                expand_rust_use_expr(&next_prefix, part, out);
            }
            return;
        }
    }

    let without_alias = expr.split(" as ").next().unwrap_or(expr).trim();
    let leaf = without_alias.trim_matches(':').trim();
    if leaf.is_empty() {
        return;
    }
    let full = if leaf == "self" {
        prefix.to_string()
    } else if prefix.is_empty() {
        leaf.to_string()
    } else {
        format!("{prefix}::{leaf}")
    };
    if !full.is_empty() {
        out.push(full);
    }
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&s[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}
