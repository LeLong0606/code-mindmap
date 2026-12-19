---
title: "Phase 2: Roslyn Batch Sidecar CLI"
status: done
---

# Phase 2: Roslyn Batch Sidecar CLI

## Overview

Build a standalone, short-lived .NET CLI (`tools/roslyn-graph`) that uses `MSBuildLocator` and Roslyn's `MSBuildWorkspace` to extract exact C# cross-file dependency edges from `.sln` / `.csproj` files, write them to JSON, and exit immediately so no persistent RAM-heavy server remains resident.

## Target Files

- `tools/roslyn-graph/roslyn-graph.csproj` (new)
- `tools/roslyn-graph/Program.cs` (new)

## Requirements

- [ ] Target `.NET` console app (`tools/roslyn-graph/roslyn-graph.csproj`) referencing `Microsoft.Build.Locator`, `Microsoft.CodeAnalysis.CSharp.Workspaces`, and `Microsoft.CodeAnalysis.Workspaces.MSBuild`.
- [ ] CLI interface: `roslyn-graph <sln-or-csproj-path> --root <workspace-root> --out <json-path>`.
- [ ] Register Visual Studio / MSBuild instance via `MSBuildLocator.RegisterDefaults()` (with clear diagnostic error if no MSBuild instance is found).
- [ ] Open `.sln` (or `.csproj`) via `MSBuildWorkspace.Create()`, recording workspace diagnostics without crashing the entire run if individual legacy projects have non-fatal warnings.
- [ ] Skip generated documents (`*.Designer.cs`, `*.g.cs`, `*.g.i.cs`, `*.generated.cs`, `*.AssemblyInfo.cs`) and files outside `--root`.
- [ ] Walk each document's `SyntaxTree` + `SemanticModel` to extract references to user-defined symbols (`INamedTypeSymbol`, `IMethodSymbol`, `IPropertySymbol`, `IFieldSymbol`) whose declaring syntax trees live in another workspace `.cs` file:
  - Base types / implemented interfaces (`BaseListSyntax`)
  - Object creations (`ObjectCreationExpressionSyntax`, `ImplicitObjectCreationExpressionSyntax`)
  - Type references (`IdentifierNameSyntax` / `GenericNameSyntax` / `MemberAccessExpressionSyntax` / `InvocationExpressionSyntax`)
- [ ] Normalize paths relative to `--root` with forward slashes (`/`) matching `CodeGraph::normalize_rel`.
- [ ] Deduplicate `(from, to, symbol)` tuples (excluding self-edges `from == to`) and write compact JSON:
  ```json
  {
    "solution": "SCTVSoft.sln",
    "projectCount": 14,
    "documentCount": 1820,
    "edges": [
      { "from": "UserInterface/frmMain.cs", "to": "Process/clsLogin.cs", "symbol": "clsLogin" }
    ],
    "warnings": []
  }
  ```
- [ ] Exit with code `0` on success, non-zero with concise stderr message on missing MSBuild or fatal load failure.

## Implementation Steps

1. Scaffold `tools/roslyn-graph/roslyn-graph.csproj` and restore NuGet packages.
2. Implement `tools/roslyn-graph/Program.cs`:
   - Parse CLI args (`<target>`, `--root`, `--out`).
   - Register `MSBuildLocator` before any `Microsoft.CodeAnalysis` types are JIT-loaded (separate helper method).
   - Load solution/project with `MSBuildWorkspace`, build a `HashSet<string>` of valid workspace `.cs` paths, and traverse each document's `SemanticModel` in parallel or batched async.
   - Map `SymbolInfo.Symbol?.DeclaringSyntaxReferences` back to source file paths, normalize relative paths, deduplicate edges, and serialize JSON to `--out`.
3. Test directly via CLI against `D:\Soft_v3\SCTVSoft.sln`.

## Todo

- [ ] Create `tools/roslyn-graph/roslyn-graph.csproj` with `MSBuildLocator` and `Microsoft.CodeAnalysis.Workspaces.MSBuild`
- [ ] Implement `tools/roslyn-graph/Program.cs` with `MSBuildLocator` isolation, `SemanticModel` edge extraction, path normalization, and JSON output
- [ ] Verify `dotnet build tools/roslyn-graph` succeeds
- [ ] Dry-run `roslyn-graph` against `D:\Soft_v3\SCTVSoft.sln` and inspect output JSON

## Verification & Success Criteria

- `dotnet build D:\code-mindmap\tools\roslyn-graph\roslyn-graph.csproj` exits `0`.
- Running `dotnet run --project D:\code-mindmap\tools\roslyn-graph -- D:\Soft_v3\SCTVSoft.sln --root D:\Soft_v3 --out <tmp.json>` completes cleanly, exits `0`, and produces JSON containing verified cross-project edges (e.g., `UserInterface/*` -> `Process/*` or `DataAccess/*`) with zero `*.Designer.cs` paths.
