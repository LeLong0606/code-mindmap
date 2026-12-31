using System.Collections.Concurrent;
using System.Runtime.CompilerServices;
using System.Text.Json;
using System.Text.Json.Serialization;
using Microsoft.Build.Locator;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.CSharp;
using Microsoft.CodeAnalysis.CSharp.Syntax;
using Microsoft.CodeAnalysis.MSBuild;

namespace RoslynGraph;

internal sealed record EdgeRecord(
    [property: JsonPropertyName("from")] string From,
    [property: JsonPropertyName("to")] string To,
    [property: JsonPropertyName("symbol")] string Symbol);

internal sealed record GraphOutput(
    [property: JsonPropertyName("solution")] string Solution,
    [property: JsonPropertyName("projectCount")] int ProjectCount,
    [property: JsonPropertyName("documentCount")] int DocumentCount,
    [property: JsonPropertyName("edges")] List<EdgeRecord> Edges,
    [property: JsonPropertyName("warnings")] List<string> Warnings);

internal sealed class CaseInsensitiveEdgeKeyComparer : IEqualityComparer<(string From, string To)>
{
    public static readonly CaseInsensitiveEdgeKeyComparer Instance = new();

    public bool Equals((string From, string To) x, (string From, string To) y)
    {
        return string.Equals(x.From, y.From, StringComparison.OrdinalIgnoreCase)
            && string.Equals(x.To, y.To, StringComparison.OrdinalIgnoreCase);
    }

    public int GetHashCode((string From, string To) obj)
    {
        var hash = new HashCode();
        hash.Add(obj.From, StringComparer.OrdinalIgnoreCase);
        hash.Add(obj.To, StringComparer.OrdinalIgnoreCase);
        return hash.ToHashCode();
    }
}

internal static class Program
{
    public static async Task<int> Main(string[] args)
    {
        if (args.Length < 1)
        {
            Console.Error.WriteLine("Usage: roslyn-graph <sln-or-csproj> --root <workspace-root> --out <json-path>");
            return 2;
        }

        string targetPath = Path.GetFullPath(args[0]);
        string? rootArg = null;
        string? outArg = null;

        for (int i = 1; i < args.Length; i++)
        {
            if (args[i] == "--root" && i + 1 < args.Length)
            {
                rootArg = args[++i];
            }
            else if (args[i] == "--out" && i + 1 < args.Length)
            {
                outArg = args[++i];
            }
        }

        string workspaceRoot = Path.GetFullPath(rootArg ?? Path.GetDirectoryName(targetPath) ?? ".");
        string? outPath = outArg is not null ? Path.GetFullPath(outArg) : null;

        if (!File.Exists(targetPath))
        {
            Console.Error.WriteLine($"Target not found: {targetPath}");
            return 3;
        }

        try
        {
            RegisterMsBuild();
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"Failed to locate MSBuild: {ex.Message}");
            return 4;
        }

        try
        {
            var result = await AnalyzeAsync(targetPath, workspaceRoot);
            string json = JsonSerializer.Serialize(result, new JsonSerializerOptions
            {
                WriteIndented = false
            });

            if (!string.IsNullOrEmpty(outPath))
            {
                string? dir = Path.GetDirectoryName(outPath);
                if (!string.IsNullOrEmpty(dir))
                {
                    Directory.CreateDirectory(dir);
                }
                await File.WriteAllTextAsync(outPath, json);
            }
            else
            {
                Console.WriteLine(json);
            }

            return 0;
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"Roslyn analysis failed: {ex}");
            return 5;
        }
    }

    [MethodImpl(MethodImplOptions.NoInlining)]
    private static void RegisterMsBuild()
    {
        if (MSBuildLocator.IsRegistered)
        {
            return;
        }

        var sdkInstance = MSBuildLocator.QueryVisualStudioInstances(
                new VisualStudioInstanceQueryOptions { DiscoveryTypes = DiscoveryType.DotNetSdk })
            .OrderByDescending(i => i.Version)
            .FirstOrDefault();

        if (sdkInstance is not null)
        {
            MSBuildLocator.RegisterInstance(sdkInstance);
            return;
        }

        MSBuildLocator.RegisterDefaults();
    }

    [MethodImpl(MethodImplOptions.NoInlining)]
    private static async Task<GraphOutput> AnalyzeAsync(string targetPath, string workspaceRoot)
    {
        var warnings = new ConcurrentBag<string>();
        var props = new Dictionary<string, string>
        {
            ["DesignTimeBuild"] = "true",
            ["BuildingInsideVisualStudio"] = "true",
            ["SkipInvalidConfigurations"] = "true"
        };

        using var workspace = MSBuildWorkspace.Create(props);
        workspace.RegisterWorkspaceFailedHandler(e =>
        {
            if (warnings.Count < 50)
            {
                warnings.Add($"{e.Diagnostic.Kind}: {e.Diagnostic.Message}");
            }
        });

        List<Project> projects;
        if (targetPath.EndsWith(".sln", StringComparison.OrdinalIgnoreCase))
        {
            var sln = await workspace.OpenSolutionAsync(targetPath);
            projects = sln.Projects.ToList();
        }
        else
        {
            var proj = await workspace.OpenProjectAsync(targetPath);
            projects = [proj];
        }

        string normRoot = NormalizeDir(workspaceRoot);
        var relPathCache = new ConcurrentDictionary<string, string?>(
            OperatingSystem.IsWindows() ? StringComparer.OrdinalIgnoreCase : StringComparer.Ordinal);
        var edgeMap = new ConcurrentDictionary<(string From, string To), string>(CaseInsensitiveEdgeKeyComparer.Instance);
        int processedDocs = 0;

        foreach (var proj in projects)
        {
            var projDocs = proj.Documents
                .Where(d => !string.IsNullOrEmpty(d.FilePath)
                            && !IsGeneratedFile(d.FilePath!)
                            && TryGetRelPathCached(normRoot, d.FilePath!, relPathCache, out _))
                .ToList();

            if (projDocs.Count == 0)
            {
                continue;
            }

            await Parallel.ForEachAsync(projDocs, new ParallelOptions
            {
                MaxDegreeOfParallelism = Math.Max(2, Environment.ProcessorCount / 2)
            }, async (doc, ct) =>
            {
                if (!TryGetRelPathCached(normRoot, doc.FilePath!, relPathCache, out string fromRel))
                {
                    return;
                }

                var model = await doc.GetSemanticModelAsync(ct);
                var root = await doc.GetSyntaxRootAsync(ct);
                if (model is null || root is null)
                {
                    return;
                }

                Interlocked.Increment(ref processedDocs);

                foreach (var node in root.DescendantNodes())
                {
                    if ((node is IdentifierNameSyntax || node is GenericNameSyntax)
                        && ((node.Parent is MemberAccessExpressionSyntax parentMae && parentMae.Name == node)
                            || node.Parent is QualifiedNameSyntax
                            || (node.Parent is ObjectCreationExpressionSyntax parentOce && parentOce.Type == node)
                            || (node.Parent is SimpleBaseTypeSyntax parentSbt && parentSbt.Type == node)))
                    {
                        continue;
                    }

                    ISymbol? symbol = node switch
                    {
                        ObjectCreationExpressionSyntax oce => model.GetSymbolInfo(oce.Type, ct).Symbol,
                        ImplicitObjectCreationExpressionSyntax ioce => model.GetTypeInfo(ioce, ct).Type,
                        SimpleBaseTypeSyntax sbt => model.GetSymbolInfo(sbt.Type, ct).Symbol,
                        QualifiedNameSyntax qns when qns.Parent is not QualifiedNameSyntax => model.GetSymbolInfo(qns, ct).Symbol,
                        IdentifierNameSyntax ins => model.GetSymbolInfo(ins, ct).Symbol,
                        GenericNameSyntax gns => model.GetSymbolInfo(gns, ct).Symbol,
                        MemberAccessExpressionSyntax mae => model.GetSymbolInfo(mae, ct).Symbol,
                        InvocationExpressionSyntax ies => model.GetSymbolInfo(ies, ct).Symbol,
                        _ => null
                    };

                    if (symbol is null)
                    {
                        continue;
                    }

                    // Only track concrete type/member references; skip namespaces, locals, parameters, and type params
                    if (symbol is not (INamedTypeSymbol or IMethodSymbol or IPropertySymbol or IFieldSymbol or IEventSymbol))
                    {
                        continue;
                    }

                    // For members, resolve to their containing type when available so we don't duplicate
                    ITypeSymbol? targetType = symbol as INamedTypeSymbol ?? symbol.ContainingType;
                    ISymbol declSource = targetType ?? symbol;

                    foreach (var decl in declSource.DeclaringSyntaxReferences)
                    {
                        string? targetFile = decl.SyntaxTree.FilePath;
                        if (string.IsNullOrEmpty(targetFile) || IsGeneratedFile(targetFile))
                        {
                            continue;
                        }
                        if (!TryGetRelPathCached(normRoot, targetFile, relPathCache, out string toRel))
                        {
                            continue;
                        }
                        if (string.Equals(fromRel, toRel, StringComparison.OrdinalIgnoreCase))
                        {
                            continue;
                        }

                        string symName = targetType?.Name ?? symbol.Name;
                        if (!string.IsNullOrWhiteSpace(symName))
                        {
                            edgeMap.TryAdd((fromRel, toRel), symName);
                        }
                    }
                }
            });
        }

        var edges = edgeMap
            .OrderBy(kv => kv.Key.From, StringComparer.OrdinalIgnoreCase)
            .ThenBy(kv => kv.Key.To, StringComparer.OrdinalIgnoreCase)
            .Select(kv => new EdgeRecord(kv.Key.From, kv.Key.To, kv.Value))
            .ToList();

        return new GraphOutput(
            Solution: Path.GetFileName(targetPath),
            ProjectCount: projects.Count,
            DocumentCount: processedDocs,
            Edges: edges,
            Warnings: warnings.Distinct().Take(25).ToList());
    }

    private static string NormalizeDir(string dir)
    {
        string full = Path.GetFullPath(dir).TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);
        return full + Path.DirectorySeparatorChar;
    }

    private static bool TryGetRelPathCached(
        string normRoot,
        string filePath,
        ConcurrentDictionary<string, string?> cache,
        out string rel)
    {
        string? cached = cache.GetOrAdd(
            filePath,
            fp => TryGetRelPath(normRoot, fp, out string r) ? r : null);
        if (cached is null)
        {
            rel = string.Empty;
            return false;
        }
        rel = cached;
        return true;
    }

    private static bool TryGetRelPath(string normRoot, string filePath, out string rel)
    {
        string full = Path.GetFullPath(filePath);
        if (!full.StartsWith(normRoot, StringComparison.OrdinalIgnoreCase))
        {
            rel = string.Empty;
            return false;
        }
        rel = full.Substring(normRoot.Length).Replace('\\', '/');
        return true;
    }

    private static bool IsGeneratedFile(string filePath)
    {
        string name = Path.GetFileName(filePath).ToLowerInvariant();
        return name.EndsWith(".designer.cs")
               || name.EndsWith(".g.cs")
               || name.EndsWith(".g.i.cs")
               || name.EndsWith(".generated.cs")
               || name.EndsWith(".assemblyinfo.cs");
    }
}
