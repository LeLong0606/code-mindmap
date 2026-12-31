use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use quick_xml::events::Event;
use quick_xml::Reader;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectReferenceMeta {
    pub project_rel: String,
    pub referenced_csproj_rel: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualResourceRef {
    pub source_rel: String,
    pub target_name: String,
    pub kind: String,
}

#[derive(Debug, Default)]
pub struct DotnetMetaExtract {
    pub project_refs: Vec<ProjectReferenceMeta>,
    pub virtual_refs: Vec<VirtualResourceRef>,
}

fn normalize_rel(root: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(root)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
}

fn resolve_rel_path(base_dir: &Path, raw_inc: &str) -> PathBuf {
    let cleaned = raw_inc.replace('\\', "/");
    let mut out = base_dir.to_path_buf();
    for seg in cleaned.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    out
}

pub fn parse_csproj_xml(
    xml: &str,
    csproj_dir: &Path,
    csproj_rel: &str,
    root: &Path,
) -> Vec<ProjectReferenceMeta> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut refs = Vec::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if local.eq_ignore_ascii_case("ProjectReference") {
                    for attr in e.attributes().flatten() {
                        let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                        if key.eq_ignore_ascii_case("Include") {
                            let val = String::from_utf8_lossy(&attr.value).to_string();
                            let target_abs = resolve_rel_path(csproj_dir, &val);
                            let target_rel = normalize_rel(root, &target_abs)
                                .unwrap_or_else(|| val.replace('\\', "/"));
                            refs.push(ProjectReferenceMeta {
                                project_rel: csproj_rel.to_string(),
                                referenced_csproj_rel: target_rel,
                            });
                        }
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    refs
}

pub fn parse_config_xml(xml: &str, source_rel: &str) -> Vec<VirtualResourceRef> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut out = Vec::new();
    let mut buf = Vec::new();
    let mut in_conn_strings = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if local.eq_ignore_ascii_case("connectionStrings") {
                    in_conn_strings = true;
                } else if local.eq_ignore_ascii_case("endpoint") {
                    for attr in e.attributes().flatten() {
                        let k = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                        if k.eq_ignore_ascii_case("address") {
                            let v = String::from_utf8_lossy(&attr.value).to_string();
                            if !v.trim().is_empty() {
                                out.push(VirtualResourceRef {
                                    source_rel: source_rel.to_string(),
                                    target_name: v,
                                    kind: "endpoint".to_string(),
                                });
                            }
                        }
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if in_conn_strings && local.eq_ignore_ascii_case("add") {
                    for attr in e.attributes().flatten() {
                        let k = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                        if k.eq_ignore_ascii_case("name") {
                            let v = String::from_utf8_lossy(&attr.value).to_string();
                            if !v.trim().is_empty() {
                                out.push(VirtualResourceRef {
                                    source_rel: source_rel.to_string(),
                                    target_name: format!("db:{v}"),
                                    kind: "connectionString".to_string(),
                                });
                            }
                        }
                    }
                } else if local.eq_ignore_ascii_case("endpoint") {
                    for attr in e.attributes().flatten() {
                        let k = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                        if k.eq_ignore_ascii_case("address") {
                            let v = String::from_utf8_lossy(&attr.value).to_string();
                            if !v.trim().is_empty() {
                                out.push(VirtualResourceRef {
                                    source_rel: source_rel.to_string(),
                                    target_name: v,
                                    kind: "endpoint".to_string(),
                                });
                            }
                        }
                    }
                }
            }
            Ok(Event::End(e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if local.eq_ignore_ascii_case("connectionStrings") {
                    in_conn_strings = false;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

pub fn extract_sql_proc_literals(source: &str, source_rel: &str) -> Vec<VirtualResourceRef> {
    const MAX_SQL_SCAN_BYTES: usize = 512 * 1024;
    let slice = if source.len() > MAX_SQL_SCAN_BYTES {
        let mut end = MAX_SQL_SCAN_BYTES;
        while end > 0 && !source.is_char_boundary(end) {
            end -= 1;
        }
        &source[..end]
    } else {
        source
    };
    let mut found = HashSet::new();
    let mut out = Vec::new();
    let bytes = slice.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i + 1;
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                if bytes[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            if i < bytes.len() {
                let lit = &slice[start..i];
                let trimmed = lit.trim();
                let upper = trimmed.to_ascii_uppercase();
                let candidate = if upper.starts_with("EXEC ") {
                    let orig_rest = trimmed[5..].trim();
                    orig_rest.split(|c: char| c.is_whitespace() || c == '(' || c == ';').next()
                } else if trimmed.starts_with("sp_") || trimmed.starts_with("usp_") {
                    Some(trimmed)
                } else {
                    None
                };
                if let Some(sp) = candidate {
                    if sp.len() >= 4
                        && sp.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
                        && found.insert(sp.to_string())
                    {
                        out.push(VirtualResourceRef {
                            source_rel: source_rel.to_string(),
                            target_name: format!("sp:{sp}"),
                            kind: "storedProc".to_string(),
                        });
                    }
                }
                let _ = upper;
            }
        }
        i += 1;
    }
    out
}

#[allow(dead_code)]
pub fn scan_dotnet_metadata(root: &Path) -> DotnetMetaExtract {
    let mut extract = DotnetMetaExtract::default();
    let walker = WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(true)
        .build();

    for dent in walker.flatten() {
        if !dent.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let path = dent.path();
        let fname = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let Some(rel) = normalize_rel(root, path) else {
            continue;
        };

        if fname.ends_with(".csproj") {
            if let Ok(text) = std::fs::read_to_string(path) {
                let parent = path.parent().unwrap_or(root);
                extract
                    .project_refs
                    .extend(parse_csproj_xml(&text, parent, &rel, root));
            }
        } else if fname == "app.config" || fname == "web.config" {
            if let Ok(text) = std::fs::read_to_string(path) {
                extract.virtual_refs.extend(parse_config_xml(&text, &rel));
            }
        }
    }
    extract
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p3_r6_extracts_csproj_project_refs_app_config_and_sql_procs() {
        let root = Path::new("D:/Soft_v3");
        let csproj = r#"
        <Project Sdk="Microsoft.NET.Sdk">
          <ItemGroup>
            <ProjectReference Include="..\DataAccess\DataAccess.csproj" />
          </ItemGroup>
        </Project>"#;
        let prefs = parse_csproj_xml(
            csproj,
            Path::new("D:/Soft_v3/Process"),
            "Process/Process.csproj",
            root,
        );
        assert_eq!(prefs.len(), 1);
        assert_eq!(prefs[0].referenced_csproj_rel, "DataAccess/DataAccess.csproj");

        let cfg = r#"
        <configuration>
          <connectionStrings>
            <add name="MainSqlDb" connectionString="Server=.;Database=Soft;" />
          </connectionStrings>
          <system.serviceModel>
            <client>
              <endpoint address="http://localhost:8080/Billing.svc" />
            </client>
          </system.serviceModel>
        </configuration>"#;
        let vrefs = parse_config_xml(cfg, "UserInterface/App.config");
        assert!(vrefs.iter().any(|v| v.target_name == "db:MainSqlDb"));
        assert!(vrefs.iter().any(|v| v.target_name == "http://localhost:8080/Billing.svc"));

        let cs_src = r#"var cmd = new SqlCommand("sp_UpdateInvoice", conn); var q = "EXEC usp_SyncStock @id";"#;
        let sql_refs = extract_sql_proc_literals(cs_src, "Process/Billing.cs");
        assert!(sql_refs.iter().any(|r| r.target_name == "sp:sp_UpdateInvoice"));
        assert!(sql_refs.iter().any(|r| r.target_name == "sp:usp_SyncStock"));
    }

    #[test]
    fn p6_extract_sql_proc_literals_respects_512kb_cap() {
        let mut src = String::from(r#"var first = "sp_InsideLimit";"#);
        src.push('\n');
        while src.len() < 520 * 1024 {
            src.push_str("// filler padding line for 512kb limit\n");
        }
        src.push_str(r#"var second = "sp_BeyondLimit";"#);
        let refs = extract_sql_proc_literals(&src, "Data/Repo.cs");
        assert!(refs.iter().any(|r| r.target_name == "sp:sp_InsideLimit"));
        assert!(
            !refs.iter().any(|r| r.target_name == "sp:sp_BeyondLimit"),
            "extract_sql_proc_literals must stop at 512 KB"
        );
    }
}
