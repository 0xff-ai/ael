import { z } from 'zod';
import { EditContractBatch, HistoryReport, RenderedContext } from './schema';

export const SnapshotIndex = z.strictObject({
  entities: z.record(z.string(), z.number().int().nonnegative()),
  files: z.record(
    z.string(),
    z.strictObject({ index: z.number().int().nonnegative(), hasSource: z.boolean() }),
  ),
});

export const EntitySnapshot = z.strictObject({
  context: RenderedContext,
  essential: z.array(z.string()),
  history: HistoryReport,
});

export const FileSnapshot = z.strictObject({ contract: EditContractBatch });

export interface SourceSliceResult {
  file: string;
  start: number;
  end: number;
  total: number;
  lines: string[];
}

/**
 * Slice a 1-based inclusive `[start, end]` window (capped to 400 lines) from `lines`,
 * returning `undefined` when query parameters are missing or out of bounds.
 */
export function sliceSourceLines(
  file: string,
  lines: readonly string[],
  params: URLSearchParams,
): SourceSliceResult | undefined {
  const start = Number(params.get('start'));
  const requestedEnd = Number(params.get('end'));
  if (
    !Number.isSafeInteger(start) ||
    !Number.isSafeInteger(requestedEnd) ||
    start < 1 ||
    requestedEnd < start
  ) {
    return undefined;
  }
  const end = Math.min(requestedEnd, start + 399, lines.length);
  return { file, start, end, total: lines.length, lines: lines.slice(start - 1, end) };
}
