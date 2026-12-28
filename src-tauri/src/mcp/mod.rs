use std::io::{self, BufRead, Write};
use std::path::Path;

use serde_json::{json, Value};

use crate::graph::CodeGraph;
use crate::indexer::index_workspace;

pub fn handle_mcp_request(g: &CodeGraph, req: &Value) -> Option<Value> {
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let id = req.get("id").cloned();

    // Notifications carry no id and expect no response
    id.as_ref()?;
    let id_val = id.unwrap();

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "code-mindmap-mcp", "version": env!("CARGO_PKG_VERSION") }
            }
        })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "result": {
                "tools": [
                    {
                        "name": "get_blast_radius",
                        "description": "Compute reverse caller blast radius for a relative file path",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "relPath": { "type": "string" },
                                "maxDepth": { "type": "integer", "default": 3 }
                            },
                            "required": ["relPath"]
                        }
                    },
                    {
                        "name": "get_cycle_breakers",
                        "description": "Return circular dependency SCC groups and candidate edges to break them",
                        "inputSchema": { "type": "object", "properties": {} }
                    },
                    {
                        "name": "export_module_pack",
                        "description": "Export dependency summary for all files under a folder prefix",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "folderPrefix": { "type": "string" }
                            },
                            "required": ["folderPrefix"]
                        }
                    }
                ]
            }
        })),
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or(Value::Null);
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(Value::Null);

            let tool_result = match name {
                "get_blast_radius" => {
                    let rel = args.get("relPath").and_then(Value::as_str).unwrap_or("");
                    let depth = args.get("maxDepth").and_then(Value::as_u64).unwrap_or(3) as usize;
                    match g.file_by_rel_path(rel).and_then(|fid| g.compute_impact(fid, depth, 50)) {
                        Some(impact) => json!({
                            "target": rel,
                            "totalAffected": impact.total_affected,
                            "byFolder": impact.by_folder,
                            "affectedFiles": impact.nodes.iter().filter_map(|n| {
                                g.files.get(n.file_id).map(|f| json!({
                                    "relPath": f.rel_path,
                                    "depth": n.depth
                                }))
                            }).collect::<Vec<_>>()
                        }),
                        None => json!({ "error": format!("File not found: {rel}") }),
                    }
                }
                "get_cycle_breakers" => {
                    let sccs = g.find_cycle_groups();
                    let groups: Vec<Value> = sccs
                        .iter()
                        .map(|grp| {
                            let files: Vec<&str> = grp
                                .iter()
                                .filter_map(|&fid| g.files.get(fid).map(|f| f.rel_path.as_str()))
                                .collect();
                            json!({ "size": files.len(), "files": files })
                        })
                        .collect();
                    json!({ "cycleCount": groups.len(), "groups": groups })
                }
                "export_module_pack" => {
                    let prefix = args.get("folderPrefix").and_then(Value::as_str).unwrap_or("");
                    let matched: Vec<Value> = g
                        .files
                        .iter()
                        .filter(|f| f.rel_path.starts_with(prefix))
                        .take(100)
                        .map(|f| {
                            json!({
                                "relPath": f.rel_path,
                                "language": f.language,
                                "usedByCount": g.used_by.get(&f.id).map_or(0, Vec::len),
                                "importCount": g.imports.get(&f.id).map_or(0, Vec::len),
                                "symbols": f.symbols.iter().take(12).map(|s| &s.name).collect::<Vec<_>>()
                            })
                        })
                        .collect();
                    json!({ "folderPrefix": prefix, "fileCount": matched.len(), "files": matched })
                }
                _ => json!({ "error": format!("Unknown tool: {name}") }),
            };

            Some(json!({
                "jsonrpc": "2.0",
                "id": id_val,
                "result": {
                    "content": [{
                        "type": "text",
                        "text": serde_json::to_string_pretty(&tool_result).unwrap_or_default()
                    }]
                }
            }))
        }
        _ => Some(json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "error": { "code": -32601, "message": format!("Method not found: {method}") }
        })),
    }
}

pub fn run_mcp_stdio(workspace_root: &Path) -> Result<(), String> {
    let g = index_workspace(workspace_root, None)?;
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let Ok(raw) = line else {
            break;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(req) = serde_json::from_str::<Value>(trimmed) {
            if let Some(resp) = handle_mcp_request(&g, &req) {
                let serialized = serde_json::to_string(&resp).unwrap_or_default();
                let _ = writeln!(stdout, "{serialized}");
                let _ = stdout.flush();
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::model::{EdgeKind, FileNode, RefEdge};
    use std::path::PathBuf;

    fn sample_graph() -> CodeGraph {
        let mut g = CodeGraph::default();
        for (id, rel) in [(0, "DAL/Repo.cs"), (1, "BLL/OrderSvc.cs"), (2, "UI/OrderForm.cs")] {
            g.files.push(FileNode {
                id,
                rel_path: rel.into(),
                abs_path: PathBuf::from(rel),
                language: "csharp".into(),
                mtime_ms: 1,
                symbols: vec![],
                is_god_file: false,
                syntax_error_count: 0,
                has_designer_merged: false,
            });
        }
        g.rebuild_adjacency(vec![
            RefEdge { from_file: 1, to_file: 0, kind: EdgeKind::Call, symbol_hint: None },
            RefEdge { from_file: 2, to_file: 1, kind: EdgeKind::Call, symbol_hint: None },
            RefEdge { from_file: 0, to_file: 1, kind: EdgeKind::Call, symbol_hint: None },
        ]);
        g
    }

    #[test]
    fn p4_r4_mcp_lists_and_executes_architecture_tools() {
        let g = sample_graph();
        let list_req = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
        let list_resp = handle_mcp_request(&g, &list_req).unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 3);

        let blast_req = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "get_blast_radius",
                "arguments": { "relPath": "DAL/Repo.cs", "maxDepth": 3 }
            }
        });
        let blast_resp = handle_mcp_request(&g, &blast_req).unwrap();
        let text = blast_resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("\"totalAffected\": 2"));

        let cyc_req = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "get_cycle_breakers", "arguments": {} }
        });
        let cyc_resp = handle_mcp_request(&g, &cyc_req).unwrap();
        let cyc_text = cyc_resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(cyc_text.contains("\"cycleCount\": 1"));
    }
}
