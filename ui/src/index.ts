// Public library entrypoint for `ael-ui`: embed or extend the AEL Workbench with custom
// perspectives without patching internal files.
export {
  ApiError,
  graphQuery,
  NetworkError,
  snapshotRoot,
  staticDemo,
  useGraph,
  workspaceApiBase,
} from './ael/api';
export { bodyOf } from './ael/body';
export type { Graph } from './ael/graph';
export { type EntityKind, keyOf, layerOf, parseKey } from './ael/keys';
export type { ShowEntityDetail } from './ael/schema';
export {
  atDocument,
  atMap,
  atSpec,
  carried,
  overlaysOf,
  type ShellSearch,
  shellSearch,
} from './ael/search';
export { titleOf } from './ael/title';
export { useShellLayout } from './app/document';
export { oneColumn } from './app/frame';
export { useMarks } from './app/marks';
export { atPerspective, definePerspective, type WorkbenchPerspective } from './app/perspective';
export { DelayedReading } from './app/states';
export { Canvas } from './atlas/Canvas';
export { type Highlight, rollMarks, visibleEdges } from './atlas/focus';
export { nodeTitle } from './atlas/geometry';
export { levelOf, openParam, type Projection, project, systemView } from './atlas/projection';
export { useAtlasDrawing } from './atlas/useAtlasDrawing';
export { HazardSwatch } from './atoms';
export { Path } from './atoms/Path';
export { SWITCH } from './chrome/controls';
export { Workbench } from './Workbench';
