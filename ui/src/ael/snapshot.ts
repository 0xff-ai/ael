import { z } from 'zod';
import type { SourceSlice } from './schema';
import { EditContractBatch, HistoryReport, RenderedContext, safeRecord } from './schema';
import { SOURCE_CHUNK } from './source';

export const SnapshotIndex = z.strictObject({
  entities: safeRecord(z.number().int().nonnegative()),
  files: safeRecord(
    z.strictObject({ index: z.number().int().nonnegative(), hasSource: z.boolean() }),
  ),
});
export type SnapshotIndex = z.infer<typeof SnapshotIndex>;

export const EntitySnapshot = z.strictObject({
  context: RenderedContext,
  essential: z.array(z.string()),
  history: HistoryReport,
});
export type EntitySnapshot = z.infer<typeof EntitySnapshot>;

export const FileSnapshot = z.strictObject({ contract: EditContractBatch });
export type FileSnapshot = z.infer<typeof FileSnapshot>;

/** A file's exported source, one string per line. */
export const SourceLines = z.array(z.string());

/**
 * Slice the 1-based inclusive window `[start, end]` (at most `SOURCE_CHUNK` lines) from `lines`, or
 * `undefined` when the window is not a valid range. A window past the last line is empty.
 */
export function sliceSourceLines(
  file: string,
  lines: readonly string[],
  start: number,
  requestedEnd: number,
): SourceSlice | undefined {
  if (
    !Number.isSafeInteger(start) ||
    !Number.isSafeInteger(requestedEnd) ||
    start < 1 ||
    requestedEnd < start
  ) {
    return undefined;
  }
  const end = Math.min(requestedEnd, start + SOURCE_CHUNK - 1, lines.length);
  return { file, start, end, total: lines.length, lines: lines.slice(start - 1, end) };
}
