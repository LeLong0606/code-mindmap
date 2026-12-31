use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Instant;
use tree_sitter::{Language, Node, Parser};

use crate::graph::{FileId, FileNode, SymbolKind, SymbolNode};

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
    pub syntax_error_count: usize,
    pub namespaces: Vec<String>,
    pub type_refs: Vec<String>,
}

const MAX_AST_DEPTH: usize = 256;
const MAX_USE_DEPTH: usize = 64;
const MAX_SCAN_BYTES: usize = 512 * 1024;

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
    let slice = truncate_to_scan_cap(source);
    let Some(tree) = parser.parse(slice, None) else {
        return ParsedFile::default();
    };
    let mut out = ParsedFile::default();
    let deadline = Instant::now();
    let _aborted = walk_node(tree.root_node(), slice.as_bytes(), lang, &deadline, 500, &mut out);
    if tree.root_node().has_error() || slice.len() < source.len() {
        if tree.root_node().has_error() && out.syntax_error_count == 0 {
            out.syntax_error_count = 1;
        }
        recover_broken_lines(source, lang, &mut out);
    }
    out
}

fn truncate_to_scan_cap(source: &str) -> &str {
    if source.len() > MAX_SCAN_BYTES {
        let mut end = MAX_SCAN_BYTES;
        while end > 0 && !source.is_char_boundary(end) {
            end -= 1;
        }
        &source[..end]
    } else {
        source
    }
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

fn extract_string_literals(root: Node, src: &[u8], out: &mut Vec<String>) {
    let mut stack: Vec<(Node, usize)> = Vec::with_capacity(16);
    stack.push((root, 0));

    while let Some((node, depth)) = stack.pop() {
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
            continue;
        }
        if k == "string" || k == "string_literal" || k == "interpreted_string_literal" {
            let raw = node_text(node, src).trim();
            let trimmed = raw.trim_matches(|c| c == '"' || c == '\'' || c == '`');
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
            continue;
        }
        if depth >= MAX_AST_DEPTH {
            continue;
        }
        let mut cursor = node.walk();
        let children: Vec<Node> = node.children(&mut cursor).collect();
        for child in children.into_iter().rev() {
            stack.push((child, depth + 1));
        }
    }
}

fn walk_node(
    root: Node,
    src: &[u8],
    lang: SupportedLang,
    started: &Instant,
    timeout_ms: u128,
    out: &mut ParsedFile,
) -> bool {
    let mut stack: Vec<(Node, usize)> = Vec::with_capacity(64);
    stack.push((root, 0));
    let mut visited = 0usize;
    let mut aborted = false;

    while let Some((node, depth)) = stack.pop() {
        visited += 1;
        if visited % 4096 == 0 && started.elapsed().as_millis() > timeout_ms {
            aborted = true;
            break;
        }

        let kind = node.kind();
        if kind == "ERROR" || node.is_missing() {
            out.syntax_error_count += 1;
        }

        let line_start = node.start_position().row + 1;
        let line_end = node.end_position().row + 1;

        if matches!(kind, "namespace_declaration" | "file_scoped_namespace_declaration") {
            if let Some(ns_node) = node.child_by_field_name("name") {
                let ns = node_text(ns_node, src).trim();
                if !ns.is_empty() && !out.namespaces.iter().any(|x| x == ns) {
                    out.namespaces.push(ns.to_string());
                }
            }
        }

        if lang == SupportedLang::CSharp {
            if kind == "object_creation_expression" {
                if let Some(t) = node.child_by_field_name("type") {
                    push_type_ref(node_text(t, src), &mut out.type_refs);
                }
            } else if kind == "variable_declaration" {
                if let Some(t) = node.child_by_field_name("type") {
                    push_type_ref(node_text(t, src), &mut out.type_refs);
                }
            } else if matches!(kind, "field_declaration" | "parameter" | "base_list") {
                let mut c = node.walk();
                for ch in node.children(&mut c) {
                    if matches!(ch.kind(), "identifier" | "type_identifier" | "qualified_name" | "generic_name") {
                        push_type_ref(node_text(ch, src), &mut out.type_refs);
                    } else if ch.kind() == "variable_declaration" {
                        if let Some(t) = ch.child_by_field_name("type") {
                            push_type_ref(node_text(t, src), &mut out.type_refs);
                        }
                    }
                }
            }
        }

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
            }
        }

        // 2. Import / dependency statements
        let skip_children = match kind {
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
                true
            }
            "export_statement" => {
                if let Some(source_node) = node.child_by_field_name("source") {
                    extract_string_literals(source_node, src, &mut out.raw_imports);
                }
                // Fall through to walk exported class/function/interface declarations!
                false
            }
            "import_from_statement" => {
                let txt = node_text(node, src);
                if let Some(cleaned) = clean_python_from_import(txt) {
                    out.raw_imports.push(cleaned);
                }
                true
            }
            "use_declaration" => {
                let txt = node_text(node, src);
                expand_rust_use(txt, &mut out.raw_imports);
                true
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
                true
            }
            "call_expression" if matches!(lang, SupportedLang::JavaScript | SupportedLang::TypeScript | SupportedLang::Tsx) => {
                let txt = node_text(node, src);
                if txt.starts_with("require(") || txt.starts_with("import(") {
                    extract_string_literals(node, src, &mut out.raw_imports);
                }
                false
            }
            _ => false,
        };

        if skip_children || depth >= MAX_AST_DEPTH {
            continue;
        }

        let mut cursor = node.walk();
        let children: Vec<Node> = node.children(&mut cursor).collect();
        for child in children.into_iter().rev() {
            stack.push((child, depth + 1));
        }
    }

    aborted
}

fn push_type_ref(raw: &str, out: &mut Vec<String>) {
    let clean = raw
        .split('<')
        .next()
        .unwrap_or(raw)
        .rsplit('.')
        .next()
        .unwrap_or(raw)
        .trim();
    if clean.len() < 2 || out.len() >= 128 {
        return;
    }
    if matches!(
        clean,
        "int" | "string" | "bool" | "void" | "var" | "object" | "decimal" | "double" | "float" | "long" | "byte" | "char"
    ) {
        return;
    }
    if clean.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && !out.iter().any(|x| x == clean)
    {
        out.push(clean.to_string());
    }
}

fn recover_broken_lines(source: &str, lang: SupportedLang, out: &mut ParsedFile) {
    if lang != SupportedLang::CSharp {
        return;
    }
    let slice = truncate_to_scan_cap(source);
    let mut extra_syms: HashSet<String> = out.symbols.iter().map(|s| s.name.clone()).collect();
    let mut seen_imports: HashSet<String> = out.raw_imports.iter().cloned().collect();
    let mut seen_namespaces: HashSet<String> = out.namespaces.iter().cloned().collect();

    for (idx, line) in slice.lines().enumerate() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("using ") {
            if let Some(ns) = rest.split(';').next() {
                let ns_clean = ns.trim();
                if !ns_clean.is_empty()
                    && !ns_clean.contains('(')
                    && seen_imports.insert(ns_clean.to_string())
                {
                    out.raw_imports.push(ns_clean.to_string());
                }
            }
        } else if let Some(rest) = trimmed.strip_prefix("namespace ") {
            let ns = rest
                .split(|c: char| c == '{' || c == ';' || c.is_whitespace())
                .next()
                .unwrap_or("")
                .trim();
            if !ns.is_empty() && seen_namespaces.insert(ns.to_string()) {
                out.namespaces.push(ns.to_string());
            }
        }
        for kw in ["class ", "interface ", "struct ", "enum "] {
            if let Some(pos) = trimmed.find(kw) {
                let before_ok = pos == 0 || trimmed.as_bytes()[pos - 1].is_ascii_whitespace();
                if before_ok {
                    let after = &trimmed[pos + kw.len()..];
                    let name = after
                        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                        .next()
                        .unwrap_or("");
                    if !name.is_empty()
                        && out.symbols.len() < 128
                        && extra_syms.insert(name.to_string())
                    {
                        let sk = match kw {
                            "interface " => SymbolKind::Interface,
                            "struct " => SymbolKind::Struct,
                            "enum " => SymbolKind::Enum,
                            _ => SymbolKind::Class,
                        };
                        out.symbols.push(SymbolNode {
                            name: name.to_string(),
                            kind: sk,
                            line_start: idx + 1,
                            line_end: idx + 1,
                        });
                    }
                }
            }
        }
    }
}

pub fn parse_csharp_designer_refs_with_parser(parser: &mut Parser, source: &str) -> Vec<String> {
    let parsed = parse_file_ast_with_parser(parser, SupportedLang::CSharp, source);
    let mut seen: HashSet<String> = parsed.type_refs.iter().cloned().collect();
    let mut refs = parsed.type_refs;
    for imp in parsed.raw_imports {
        if seen.insert(imp.clone()) {
            refs.push(imp);
        }
    }
    refs
}

#[allow(dead_code)]
pub fn parse_csharp_designer_refs(source: &str) -> Vec<String> {
    let mut parser = Parser::new();
    parse_csharp_designer_refs_with_parser(&mut parser, source)
}

/// Resolves C# dependencies via Namespace + Type-name semantic heuristic when Roslyn is unavailable.
pub fn resolve_csharp_namespace_heuristic(
    files: &[FileNode],
    file_namespaces: &[Vec<String>],
    file_raw_imports: &[Vec<String>],
    file_type_refs: &[Vec<String>],
) -> Vec<(FileId, FileId, String)> {
    let mut ns_and_type_to_file: HashMap<(&str, &str), FileId> = HashMap::new();
    let mut type_only_to_files: HashMap<&str, Vec<FileId>> = HashMap::new();

    for (fid, f) in files.iter().enumerate() {
        if f.language != "csharp" {
            continue;
        }
        let nss = &file_namespaces[fid];
        for sym in &f.symbols {
            if matches!(
                sym.kind,
                SymbolKind::Class | SymbolKind::Interface | SymbolKind::Struct | SymbolKind::Enum
            ) {
                type_only_to_files
                    .entry(sym.name.as_str())
                    .or_default()
                    .push(fid);
                for ns in nss {
                    ns_and_type_to_file
                        .entry((ns.as_str(), sym.name.as_str()))
                        .or_insert(fid);
                }
            }
        }
    }

    let mut edges = Vec::new();
    let mut seen: HashSet<(FileId, FileId)> = HashSet::new();

    for (from_id, f) in files.iter().enumerate() {
        if f.language != "csharp" {
            continue;
        }
        let mut active_nss: Vec<&str> = file_namespaces[from_id].iter().map(String::as_str).collect();
        for imp in &file_raw_imports[from_id] {
            active_nss.push(imp.as_str());
        }

        for tref in &file_type_refs[from_id] {
            let mut matched: Option<FileId> = None;
            for &ns in &active_nss {
                if let Some(&tid) = ns_and_type_to_file.get(&(ns, tref.as_str())) {
                    if tid != from_id {
                        matched = Some(tid);
                        break;
                    }
                }
            }
            if matched.is_none() {
                if let Some(cands) = type_only_to_files.get(tref.as_str()) {
                    if cands.len() == 1 && cands[0] != from_id {
                        matched = Some(cands[0]);
                    }
                }
            }
            if let Some(to_id) = matched {
                if seen.insert((from_id, to_id)) {
                    edges.push((from_id, to_id, tref.clone()));
                }
            }
        }
    }

    edges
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
    expand_rust_use_expr("", s, 0, out);
}

fn expand_rust_use_expr(prefix: &str, expr: &str, depth: usize, out: &mut Vec<String>) {
    if depth > MAX_USE_DEPTH {
        return;
    }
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
                expand_rust_use_expr(&next_prefix, part, depth + 1, out);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn p3_r2_recovers_symbols_and_imports_from_broken_csharp_syntax() {
        let broken = r#"
using Soft.Data;
using Soft.Common;
namespace Soft.Process {
#if LEGACY_BROKEN
    public void BrokenMethod( {
#endif
    public class OrderProcessor {
        public void Process() {}
    }
}
"#;
        let parsed = parse_file_ast(SupportedLang::CSharp, broken);
        assert!(parsed.syntax_error_count > 0);
        assert!(parsed.raw_imports.iter().any(|u| u == "Soft.Data"));
        assert!(parsed.symbols.iter().any(|s| s.name == "OrderProcessor"));
    }

    #[test]
    fn p3_r5_resolves_csharp_namespace_and_type_refs_without_roslyn() {
        let repo_src = "namespace Soft.Data { public class OrderRepo {} }\n";
        let svc_src = "using Soft.Data;\nnamespace Soft.App { public class OrderService { private OrderRepo _repo; public void Run() { var r = new OrderRepo(); } } }\n";

        let p_repo = parse_file_ast(SupportedLang::CSharp, repo_src);
        let p_svc = parse_file_ast(SupportedLang::CSharp, svc_src);

        let files = vec![
            FileNode {
                id: 0,
                rel_path: "Data/RepositoryFile.cs".into(),
                abs_path: PathBuf::from("Data/RepositoryFile.cs"),
                language: "csharp".into(),
                mtime_ms: 1,
                symbols: p_repo.symbols,
                ..Default::default()
            },
            FileNode {
                id: 1,
                rel_path: "App/OrderService.cs".into(),
                abs_path: PathBuf::from("App/OrderService.cs"),
                language: "csharp".into(),
                mtime_ms: 1,
                symbols: p_svc.symbols,
                ..Default::default()
            },
        ];

        let edges = resolve_csharp_namespace_heuristic(
            &files,
            &[p_repo.namespaces, p_svc.namespaces],
            &[p_repo.raw_imports, p_svc.raw_imports],
            &[p_repo.type_refs, p_svc.type_refs],
        );
        assert_eq!(edges, vec![(1, 0, "OrderRepo".to_string())]);
    }

    #[test]
    fn p6_export_class_with_from_string_does_not_extract_body_literals() {
        let ts = r#"
export { Helper } from "./helper";
export class Repo {
    query() {
        return "select * from users";
    }
}
"#;
        let parsed = parse_file_ast(SupportedLang::TypeScript, ts);
        assert!(
            parsed.raw_imports.iter().any(|r| r == "./helper"),
            "re-export from source should still be extracted: {:?}",
            parsed.raw_imports
        );
        assert!(
            !parsed.raw_imports.iter().any(|r| r.contains("select * from users")),
            "body string literal must not be extracted as import: {:?}",
            parsed.raw_imports
        );
    }

    #[test]
    fn p6_walk_node_aborts_entire_tree_on_timeout_and_depth_cap() {
        let mut deep = String::new();
        for _ in 0..300 {
            deep.push_str("{\n");
        }
        deep.push_str("function tooDeepFn() {}\n");
        for _ in 0..300 {
            deep.push_str("}\n");
        }
        let parsed = parse_file_ast(SupportedLang::JavaScript, &deep);
        assert!(
            !parsed.symbols.iter().any(|s| s.name == "tooDeepFn"),
            "symbols deeper than MAX_AST_DEPTH (256) should not be visited"
        );

        let mut wide = String::new();
        for i in 0..4200 {
            wide.push_str(&format!("let v_{i} = {i};\n"));
        }
        wide.push_str("function shouldNotBeVisitedAfterAbort() {}\n");
        let mut parser = Parser::new();
        parser
            .set_language(&SupportedLang::JavaScript.ts_language())
            .unwrap();
        let tree = parser.parse(&wide, None).unwrap();
        let mut out = ParsedFile::default();
        let expired = Instant::now()
            .checked_sub(std::time::Duration::from_secs(1))
            .unwrap_or_else(Instant::now);
        let aborted = walk_node(
            tree.root_node(),
            wide.as_bytes(),
            SupportedLang::JavaScript,
            &expired,
            0,
            &mut out,
        );
        assert!(aborted, "walk_node must abort when timeout is exceeded");
        assert!(
            !out.symbols
                .iter()
                .any(|s| s.name == "shouldNotBeVisitedAfterAbort"),
            "aborted traversal must stop immediately across sibling subtrees"
        );
    }

    #[test]
    fn p6_expand_rust_use_depth_cap_prevents_stack_overflow() {
        let mut stmt = String::from("use root");
        for i in 0..500 {
            stmt.push_str(&format!("::{{m{i}"));
        }
        stmt.push_str("::LeafItem");
        for _ in 0..500 {
            stmt.push('}');
        }
        stmt.push(';');
        let mut out = Vec::new();
        expand_rust_use(&stmt, &mut out);
        assert!(
            !out.iter().any(|item| item.contains("LeafItem")),
            "expand_rust_use_expr must stop before depth 500 (cap <= 64)"
        );
    }

    #[test]
    fn p6_recover_broken_lines_skips_non_csharp_early() {
        let mut big_cs = String::from("public class InBounds {}\n");
        while big_cs.len() < 520 * 1024 {
            big_cs.push_str("// padding line for 512kb cap test\n");
        }
        big_cs.push_str("public class Beyond512Kb {}\n");
        let mut cs_out = ParsedFile::default();
        recover_broken_lines(&big_cs, SupportedLang::CSharp, &mut cs_out);
        assert!(cs_out.symbols.iter().any(|s| s.name == "InBounds"));
        assert!(
            !cs_out.symbols.iter().any(|s| s.name == "Beyond512Kb"),
            "recover_broken_lines must cap scan at 512 KB"
        );

        let mut js_out = ParsedFile::default();
        recover_broken_lines("using FakeNs;\nclass NotCSharp {}\n", SupportedLang::JavaScript, &mut js_out);
        assert!(js_out.symbols.is_empty());
        assert!(js_out.raw_imports.is_empty());
    }

    #[test]
    fn p6_impl_item_extracts_methods_without_dead_branch() {
        let rs = r#"
struct Foo;
impl Foo {
    fn bar(&self) {}
    pub fn baz() {}
}
"#;
        let parsed = parse_file_ast(SupportedLang::Rust, rs);
        assert!(parsed.symbols.iter().any(|s| s.name == "Foo" && s.kind == SymbolKind::Struct));
        assert!(parsed.symbols.iter().any(|s| s.name == "bar" && s.kind == SymbolKind::Function));
        assert!(parsed.symbols.iter().any(|s| s.name == "baz" && s.kind == SymbolKind::Function));
    }
}
