import { memo } from 'react';
import {
  BaseEdge,
  EdgeLabelRenderer,
  getBezierPath,
  type EdgeProps,
} from '@xyflow/react';
import type { ElkEdgeSection } from '../utils/elkLayout.ts';
import { useReactFlowZoomTier } from '../utils/reactFlowZoomContext.ts';

export type ElkSplineEdgeData = {
  elkSections?: ElkEdgeSection[];
  isHighlighted?: boolean;
  accentColor?: string;
  showLabel?: boolean;
  showLabelAtZoom?: boolean;
};

function buildElkSplinePath(
  sections: ElkEdgeSection[],
  sourceX: number,
  sourceY: number,
  targetX: number,
  targetY: number
): { path: string; labelX: number; labelY: number } | null {
  const sec = sections[0];
  if (!sec) return null;

  // Preserve ELK spline during Semantic Zoom vertical handle shifts; fall back on horizontal/far drags.
  const dxStart = Math.abs(sourceX - sec.startPoint.x);
  const dyStart = Math.abs(sourceY - sec.startPoint.y);
  const dxEnd = Math.abs(targetX - sec.endPoint.x);
  const dyEnd = Math.abs(targetY - sec.endPoint.y);
  if (dxStart > 48 || dxEnd > 48 || dyStart > 260 || dyEnd > 260) {
    return null;
  }

  const rest = [...(sec.bendPoints ?? []), { x: targetX, y: targetY }];
  const parts: string[] = [`M ${sourceX} ${sourceY}`];

  let i = 0;
  while (i < rest.length) {
    if (i + 2 < rest.length) {
      const p1 = rest[i];
      const p2 = rest[i + 1];
      const p3 = rest[i + 2];
      parts.push(`C ${p1.x} ${p1.y}, ${p2.x} ${p2.y}, ${p3.x} ${p3.y}`);
      i += 3;
    } else if (i + 1 < rest.length) {
      const p1 = rest[i];
      const p2 = rest[i + 1];
      parts.push(`Q ${p1.x} ${p1.y}, ${p2.x} ${p2.y}`);
      i += 2;
    } else {
      const p1 = rest[i];
      parts.push(`L ${p1.x} ${p1.y}`);
      i += 1;
    }
  }

  const allPts = [{ x: sourceX, y: sourceY }, ...rest];
  const midPt = allPts[Math.floor(allPts.length / 2)];
  return {
    path: parts.join(' '),
    labelX: midPt.x,
    labelY: midPt.y,
  };
}

export const ElkSplineEdge = memo(function ElkSplineEdge(props: EdgeProps) {
  const edgeData = (props.data ?? {}) as ElkSplineEdgeData;
  const { showEdgeLabels } = useReactFlowZoomTier();
  const showZoomLabel = !edgeData.showLabelAtZoom || showEdgeLabels;
  const {
    id,
    sourceX,
    sourceY,
    targetX,
    targetY,
    sourcePosition,
    targetPosition,
    label,
    style,
    markerEnd,
    labelStyle,
    labelBgStyle,
  } = props;

  const isHighlighted = Boolean(edgeData.isHighlighted);
  const accentColor =
    edgeData.accentColor ?? (style?.stroke as string | undefined) ?? 'var(--accent)';
  const showLabel = edgeData.showLabel !== false && showZoomLabel;

  const spline = edgeData.elkSections?.length
    ? buildElkSplinePath(edgeData.elkSections, sourceX, sourceY, targetX, targetY)
    : null;

  let edgePath: string;
  let labelX: number;
  let labelY: number;

  if (spline) {
    edgePath = spline.path;
    labelX = spline.labelX;
    labelY = spline.labelY;
  } else {
    [edgePath, labelX, labelY] = getBezierPath({
      sourceX,
      sourceY,
      targetX,
      targetY,
      sourcePosition,
      targetPosition,
      curvature: 0.38,
    });
  }

  const labelOpacity =
    (labelStyle as { opacity?: number } | undefined)?.opacity ??
    (style as { opacity?: number } | undefined)?.opacity ??
    1;

  return (
    <>
      {isHighlighted && (
        <path
          d={edgePath}
          fill="none"
          stroke={accentColor}
          strokeWidth={6}
          strokeOpacity={0.18}
          strokeLinecap="round"
          pointerEvents="none"
        />
      )}
      <BaseEdge id={id} path={edgePath} markerEnd={markerEnd} style={style} />
      {label && showLabel && (
        <EdgeLabelRenderer>
          <div
            style={{
              position: 'absolute',
              transform: `translate(-50%, -50%) translate(${labelX}px,${labelY}px)`,
              pointerEvents: 'none',
              background: (labelBgStyle as { fill?: string } | undefined)?.fill ?? 'var(--bg-canvas)',
              color: (labelStyle as { fill?: string } | undefined)?.fill ?? 'var(--text-muted)',
              fontSize: (labelStyle as { fontSize?: number } | undefined)?.fontSize ?? 10,
              fontWeight: (labelStyle as { fontWeight?: number } | undefined)?.fontWeight ?? 500,
              fontFamily:
                (labelStyle as { fontFamily?: string } | undefined)?.fontFamily ?? 'monospace',
              opacity: labelOpacity,
              padding: '1px 6px',
              borderRadius: '9999px',
              border: '1px solid var(--border-subtle)',
              boxShadow: isHighlighted ? '0 2px 8px rgba(0, 0, 0, 0.35)' : undefined,
            }}
            className="nodrag nopan"
          >
            {label}
          </div>
        </EdgeLabelRenderer>
      )}
    </>
  );
});
