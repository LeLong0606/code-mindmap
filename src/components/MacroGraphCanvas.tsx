import { useEffect, useRef, useState } from 'react';
import { Graph } from '@antv/g6';
import { invoke } from '@tauri-apps/api/core';
import { toG6ComboData } from '../utils/microGuard.ts';
import type { ClusterGraphPayload } from '../types.ts';

type MacroGraphCanvasProps = {
  workspaceKey: string;
  refreshToken?: number;
  themeMode: 'dark' | 'light';
  depth?: number;
  selectedFolderPath?: string | null;
  onDrillDownFile: (fileId: number) => void;
};

export function MacroGraphCanvas({
  workspaceKey,
  refreshToken = 0,
  themeMode,
  depth = 1,
  selectedFolderPath,
  onDrillDownFile,
}: MacroGraphCanvasProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const graphRef = useRef<Graph | null>(null);
  const payloadRef = useRef<ClusterGraphPayload | null>(null);
  const onDrillDownRef = useRef(onDrillDownFile);
  onDrillDownRef.current = onDrillDownFile;

  const themeModeRef = useRef(themeMode);
  themeModeRef.current = themeMode;

  const selectedFolderRef = useRef(selectedFolderPath);
  selectedFolderRef.current = selectedFolderPath;

  const [summary, setSummary] = useState<{ clusters: number; edges: number; files: number } | null>(
    null
  );
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    let observer: ResizeObserver | null = null;
    let rafId = 0;

    async function mountMacroGraph() {
      const container = containerRef.current;
      if (!container) return;
      setError(null);

      try {
        const clusterPayload = await invoke<ClusterGraphPayload>('get_cluster_graph_cmd', {
          depth,
        });
        if (cancelled) return;

        payloadRef.current = clusterPayload;
        setSummary({
          clusters: clusterPayload.clusters.length,
          edges: clusterPayload.edges.length,
          files: clusterPayload.totalFiles,
        });

        const g6Data = toG6ComboData(clusterPayload);

        graphRef.current?.destroy();
        graphRef.current = null;

        const graph = new Graph({
          container,
          autoFit: 'view',
          animation: false,
          data: g6Data,
          node: {
            type: 'rect',
            style: {
              size: [210, 56],
              radius: 10,
              fill: (d) =>
                Number((d.data as { cycleCount?: number } | undefined)?.cycleCount ?? 0) > 0
                  ? themeModeRef.current === 'dark'
                    ? '#2A1718'
                    : '#FEF2F2'
                  : themeModeRef.current === 'dark'
                  ? '#1F1E1C'
                  : '#FFFFFF',
              stroke: (d) =>
                Number((d.data as { cycleCount?: number } | undefined)?.cycleCount ?? 0) > 0
                  ? '#F87171'
                  : '#D97757',
              lineWidth: 1.5,
              labelText: (d) => {
                const meta = d.data as { label?: string; fileCount?: number } | undefined;
                return `${meta?.label ?? d.id} (${meta?.fileCount ?? 0})`;
              },
              labelFill: () => (themeModeRef.current === 'dark' ? '#F4F2ED' : '#1E1D1B'),
              labelFontSize: 12,
              labelPlacement: 'center',
            },
          },
          edge: {
            type: 'cubic-horizontal',
            style: {
              endArrow: true,
              stroke: (d) =>
                (d.data as { hasCycle?: boolean } | undefined)?.hasCycle
                  ? '#F87171'
                  : themeModeRef.current === 'dark'
                  ? '#6B6A66'
                  : '#A8A59E',
              lineWidth: (d) =>
                Math.min(
                  5,
                  1 + Math.log2(1 + Number((d.data as { weight?: number } | undefined)?.weight ?? 1))
                ),
              labelText: (d) => {
                const w = Number((d.data as { weight?: number } | undefined)?.weight ?? 0);
                return w > 1 ? String(w) : '';
              },
              labelFill: () => (themeModeRef.current === 'dark' ? '#A5A39D' : '#57534E'),
              labelFontSize: 10,
            },
          },
          combo: {
            type: 'rect',
            style: {
              padding: 18,
              radius: 12,
              fill: () =>
                themeModeRef.current === 'dark'
                  ? 'rgba(217, 119, 87, 0.05)'
                  : 'rgba(217, 119, 87, 0.06)',
              stroke: () => (themeModeRef.current === 'dark' ? '#3F3E3A' : '#D6D3CD'),
              labelText: (d) => String((d.data as { label?: string } | undefined)?.label ?? d.id),
              labelFill: () => (themeModeRef.current === 'dark' ? '#A5A39D' : '#57534E'),
              labelFontSize: 11,
            },
          },
          behaviors: [
            {
              type: 'drag-canvas',
              enable: (evt: { targetType?: string }) => evt.targetType !== 'node',
            },
            {
              type: 'zoom-canvas',
              animation: false,
            },
            {
              type: 'drag-element',
              shadow: true,
              hideEdge: 'both',
            },
            {
              type: 'optimize-viewport-transform',
              debounce: 120,
            },
          ],
        });

        graph.on('node:dblclick', (evt) => {
          const cid = (evt as { target?: { id?: string } }).target?.id;
          const cluster = payloadRef.current?.clusters.find((c) => c.id === cid);
          if (cluster && cluster.entryFileId !== null) {
            onDrillDownRef.current(cluster.entryFileId);
          }
        });

        await graph.render();
        if (cancelled) {
          graph.destroy();
          return;
        }
        graphRef.current = graph;

        // Apply any folder focus requested before mount finished
        if (selectedFolderRef.current) {
          const topSeg = selectedFolderRef.current.split('/').slice(0, depth).join('/');
          const nodeId = `cluster:${topSeg}`;
          if (graph.getNodeData(nodeId)) {
            void graph.focusElement(nodeId, false).catch(() => {});
          }
        }

        observer = new ResizeObserver((entries) => {
          const entry = entries[0];
          if (!entry) return;
          const w = Math.floor(entry.contentRect.width);
          const h = Math.floor(entry.contentRect.height);
          if (w <= 0 || h <= 0) return;
          cancelAnimationFrame(rafId);
          rafId = requestAnimationFrame(() => {
            graphRef.current?.resize(w, h);
          });
        });
        observer.observe(container);
      } catch (err) {
        if (!cancelled) {
          setError(err instanceof Error ? err.message : String(err));
        }
      }
    }

    void mountMacroGraph();
    return () => {
      cancelled = true;
      cancelAnimationFrame(rafId);
      observer?.disconnect();
      graphRef.current?.destroy();
      graphRef.current = null;
    };
  }, [depth, refreshToken, workspaceKey]);

  // Repaint theme styles in-place without destroying the graph or resetting pan/zoom
  useEffect(() => {
    const graph = graphRef.current;
    if (!graph) return;
    try {
      void graph.draw();
    } catch {
      // Ignore if graph is mid-teardown
    }
  }, [themeMode]);

  useEffect(() => {
    const graph = graphRef.current;
    if (!selectedFolderPath || !graph) return;
    const topSeg = selectedFolderPath.split('/').slice(0, depth).join('/');
    const nodeId = `cluster:${topSeg}`;
    try {
      if (graph.getNodeData(nodeId)) {
        void graph.focusElement(nodeId, false).catch(() => {});
      }
    } catch {
      // Ignore if cluster node does not exist
    }
  }, [depth, selectedFolderPath]);

  return (
    <div className="relative h-full w-full overflow-hidden">
      {summary && (
        <div
          className="absolute left-1/2 top-3 z-20 flex -translate-x-1/2 items-center gap-3 rounded-xl border px-3.5 py-1.5 text-xs shadow-lg"
          style={{
            background: 'var(--bg-surface)',
            borderColor: 'var(--accent)',
            color: 'var(--text-primary)',
          }}
        >
          <span className="font-semibold" style={{ color: 'var(--accent)' }}>
            Macro Architecture Clusters
          </span>
          <span style={{ color: 'var(--text-secondary)' }}>
            {summary.clusters} clusters · {summary.edges} bundled edges · {summary.files.toLocaleString()} files
          </span>
          <span style={{ color: 'var(--text-muted)' }}>Double-click a cluster to open Micro View</span>
        </div>
      )}
      {error && (
        <div className="absolute left-1/2 top-16 z-20 -translate-x-1/2 rounded-lg border border-red-400 bg-red-950/80 px-3 py-1.5 text-xs text-red-200">
          {error}
        </div>
      )}
      <div ref={containerRef} className="h-full w-full" />
    </div>
  );
}
