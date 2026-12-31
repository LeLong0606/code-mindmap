import type { FileNodeInfo } from '../types.ts';
import type { CameraState } from './neuralFlowEngine.ts';
import { screenToWorld } from './neuralFlowEngine.ts';
import type { FlowLayoutNode } from './neuralFlowLayout.ts';

export function screenToWorldInto(
  sx: number,
  sy: number,
  camera: CameraState,
  viewportW: number,
  viewportH: number,
  out: { x: number; y: number }
): void {
  out.x = (sx - viewportW / 2) / camera.zoom + camera.x;
  out.y = (sy - viewportH / 2) / camera.zoom + camera.y;
}

export function collectVisibleNodeIndices(
  nodes: readonly FlowLayoutNode[],
  camera: CameraState,
  viewportW: number,
  viewportH: number,
  outIndices: number[],
  marginWorld = 48
): number {
  outIndices.length = 0;
  const halfW = viewportW / 2;
  const halfH = viewportH / 2;
  const minX = -halfW / camera.zoom + camera.x - marginWorld;
  const maxX = halfW / camera.zoom + camera.x + marginWorld;
  const minY = -halfH / camera.zoom + camera.y - marginWorld;
  const maxY = halfH / camera.zoom + camera.y + marginWorld;

  for (let i = 0; i < nodes.length; i += 1) {
    const n = nodes[i];
    if (n.x + n.width >= minX && n.x <= maxX && n.y + n.height >= minY && n.y <= maxY) {
      outIndices.push(i);
    }
  }
  return outIndices.length;
}

export function computeVisibleNodeIds(
  nodes: readonly FlowLayoutNode[],
  camera: CameraState,
  viewportW: number,
  viewportH: number,
  marginWorld = 48
): Set<number> {
  const tl = screenToWorld(0, 0, camera, viewportW, viewportH);
  const br = screenToWorld(viewportW, viewportH, camera, viewportW, viewportH);
  const minX = tl.x - marginWorld;
  const maxX = br.x + marginWorld;
  const minY = tl.y - marginWorld;
  const maxY = br.y + marginWorld;

  const visible = new Set<number>();
  for (const n of nodes) {
    if (n.x + n.width >= minX && n.x <= maxX && n.y + n.height >= minY && n.y <= maxY) {
      visible.add(n.id);
    }
  }
  return visible;
}

export function computeZoomAtCursor(
  camera: CameraState,
  cursorX: number,
  cursorY: number,
  viewportW: number,
  viewportH: number,
  wheelDeltaY: number,
  minZoom = 0.18,
  maxZoom = 2.6
): CameraState {
  if (wheelDeltaY === 0 || !Number.isFinite(wheelDeltaY)) {
    return camera;
  }
  const worldBefore = screenToWorld(cursorX, cursorY, camera, viewportW, viewportH);
  const factor = wheelDeltaY < 0 ? 1.12 : 1 / 1.12;
  const nextZoom = Math.max(minZoom, Math.min(maxZoom, camera.zoom * factor));
  return {
    x: worldBefore.x - (cursorX - viewportW / 2) / nextZoom,
    y: worldBefore.y - (cursorY - viewportH / 2) / nextZoom,
    zoom: nextZoom,
  };
}

export function shouldAutoFitFlowCamera(params: {
  nodeCount: number;
  workspaceKey: string;
  fittedWorkspaceKey: string | null;
  fitRequestNonce: number;
  lastFitRequestNonce: number;
}): boolean {
  if (params.nodeCount <= 0) {
    return false;
  }
  if (params.workspaceKey !== params.fittedWorkspaceKey) {
    return true;
  }
  return params.fitRequestNonce > 0 && params.fitRequestNonce !== params.lastFitRequestNonce;
}

export function shouldInitialViewportRefit(params: {
  hasMeasuredViewport: boolean;
  boxWidth: number;
  boxHeight: number;
  nodeCount: number;
  userMovedCamera: boolean;
}): boolean {
  if (params.hasMeasuredViewport || params.userMovedCamera || params.nodeCount <= 0) {
    return false;
  }
  return params.boxWidth > 0 && params.boxHeight > 0;
}

export function computeAdaptiveGridStep(
  zoom: number,
  cssW: number,
  cssH: number,
  baseStep = 36,
  maxDots = 2500
): number {
  const safeZoom = Math.max(0.05, Number.isFinite(zoom) ? zoom : 1);
  const safeW = Math.max(1, Number.isFinite(cssW) ? cssW : 1);
  const safeH = Math.max(1, Number.isFinite(cssH) ? cssH : 1);
  let step = baseStep;
  for (let k = 0; k < 20; k += 1) {
    const cols = Math.ceil(safeW / (step * safeZoom)) + 1;
    const rows = Math.ceil(safeH / (step * safeZoom)) + 1;
    if (cols * rows <= maxDots) {
      return step;
    }
    step *= 2;
  }
  return step;
}

export function shouldRunAnimationLoop(params: {
  reducedMotion: boolean;
  cameraSettled: boolean;
  particleCount: number;
  activeLivePulseCount: number;
  documentHidden: boolean;
  ambientPaused?: boolean;
}): boolean {
  if (params.reducedMotion || params.documentHidden) {
    return false;
  }
  if (!params.cameraSettled || params.activeLivePulseCount > 0) {
    return true;
  }
  if (params.ambientPaused) {
    return false;
  }
  return params.particleCount > 0;
}

export function formatNodeCardDisplay(
  file: FileNodeInfo,
  isCycle: boolean,
  isSpineHub: boolean
): { shortTitle: string; badges: string[] } {
  const base = file.relPath.split('/').pop() ?? file.relPath;
  const shortTitle = base.length <= 24 ? base : `${base.slice(0, 21)}...`;
  const badges: string[] = [];
  if (isCycle) badges.push('CYCLE');
  if (file.isGodFile) badges.push('GOD');
  if (isSpineHub) badges.push('HUB');
  return { shortTitle, badges };
}
