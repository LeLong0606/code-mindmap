import type { FileNodeInfo } from '../types.ts';
import type { CameraState } from './neuralFlowEngine.ts';
import { screenToWorld } from './neuralFlowEngine.ts';
import type { FlowLayoutNode } from './neuralFlowLayout.ts';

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
  const worldBefore = screenToWorld(cursorX, cursorY, camera, viewportW, viewportH);
  const factor = wheelDeltaY < 0 ? 1.12 : 1 / 1.12;
  const nextZoom = Math.max(minZoom, Math.min(maxZoom, camera.zoom * factor));
  return {
    x: worldBefore.x - (cursorX - viewportW / 2) / nextZoom,
    y: worldBefore.y - (cursorY - viewportH / 2) / nextZoom,
    zoom: nextZoom,
  };
}

export function shouldRunAnimationLoop(params: {
  reducedMotion: boolean;
  cameraSettled: boolean;
  particleCount: number;
  activeLivePulseCount: number;
  documentHidden: boolean;
}): boolean {
  if (params.reducedMotion || params.documentHidden) {
    return false;
  }
  return !params.cameraSettled || params.particleCount > 0 || params.activeLivePulseCount > 0;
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
