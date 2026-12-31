import { createContext, useContext } from 'react';

export type ReactFlowZoomTier = {
  isMacroZoom: boolean;
  showEdgeLabels: boolean;
};

const DEFAULT_ZOOM_TIER: ReactFlowZoomTier = {
  isMacroZoom: false,
  showEdgeLabels: true,
};

export const ReactFlowZoomContext = createContext<ReactFlowZoomTier>(DEFAULT_ZOOM_TIER);

export function useReactFlowZoomTier(): ReactFlowZoomTier {
  return useContext(ReactFlowZoomContext);
}
