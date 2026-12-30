// A whole source file, virtualized so a file of thousands of lines keeps a small DOM: numbered
// lines highlighted once the grammar has tokenized the file (plain mono until then), the `#L`
// range marked and scrolled to, and the architecture bound into the file set on the code itself.
// A band before the line an anchor starts on names the entity that binds it (a Ref), how (code,
// verifier) and what for; a rule in the gutter carries its extent; a finding of the check
// follows the line it flags. The pane scrolls on its own, both ways, so the page never does.
import type { ThemedToken } from '@pierre/highlights/core';
import { useQuery } from '@tanstack/react-query';
import { useLocation, useNavigate, useRouter } from '@tanstack/react-router';
import { useVirtualizer } from '@tanstack/react-virtual';
import { clsx } from 'clsx';
import type { MouseEvent, ReactNode } from 'react';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { match } from 'ts-pattern';
import {
  ApiError,
  anchorsQuery,
  contractQuery,
  fullSourceQuery,
  NO_SNAPSHOT_SOURCE,
  useCheckReport,
} from '../ael/api';
import { anchoredKeys } from '../ael/graph';
import { layerOf, parseKey } from '../ael/keys';
import { carried, navigateToEntity, placeForView, shellSearch } from '../ael/search';
import { Note, Ref, RuleMark, Stamp, useScope } from '../atoms';
import type { AelLineMeta, AelLink } from './aelHighlight';
import { analyzeAelLines, leadingSpaces, structuralBreaks } from './aelHighlight';
import { grammarOf, tokenize } from './highlight';
import { tokenStyle } from './SourceSnippet';
import type { LineRange, SourceAnchor, SourceFinding, SourceRow } from './sourceModel';
import {
  clampRange,
  clickRange,
  displayLines,
  lineHash,
  sourceAnchors,
  sourceFindings,
  sourceRows,
  widestLine,
} from './sourceModel';

/** A line's height: `t-mono`'s leading. */
const LINE = 20;
/** The line-number gutter's width. */
const GUTTER = 56;

const KIND_LABEL = { code: 'Code', verifier: 'Verifier' } as const;

const capitalize = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);

function aelLinkTitle(link: AelLink): string {
  if (link.kind === 'file') {
    return `Open ${link.path}`;
  }
  const parsed = parseKey(link.key);
  if (parsed === null) {
    return link.key;
  }
  const layer = capitalize(layerOf(parsed.kind));
  const kind = capitalize(parsed.kind);
  return `${kind} (${layer}) — ${parsed.id}`;
}

/** Tokens per line once the whole file has tokenized; stale results for other lines are dropped. */
function useFileTokens(file: string, lines: readonly string[] | undefined) {
  const [result, setResult] = useState<{ lines: readonly string[]; tokens: ThemedToken[][] }>();
  const grammar = grammarOf(file);
  useEffect(() => {
    if (grammar === undefined || lines === undefined || lines.length === 0) {
      return;
    }
    let live = true;
    // After the plain lines have painted.
    const frame = requestAnimationFrame(() => {
      void tokenize(grammar, lines.join('\n'))
        .then((tokens) => {
          if (live) {
            setResult({ lines, tokens });
          }
        })
        .catch(() => {});
    });
    return () => {
      live = false;
      cancelAnimationFrame(frame);
    };
  }, [grammar, lines]);
  return result !== undefined && result.lines === lines ? result.tokens : undefined;
}

interface SourceViewerProps {
  ws: string;
  file: string;
  /** The `#L` range, unclamped. */
  range: LineRange | null;
  /** The reader picked lines: the URL's hash follows. */
  onRange: (range: LineRange) => void;
  /** Fill a docked split pane without an outer border or fixed viewport calc height. */
  embedded?: boolean;
}

export function SourceViewer({ ws, file, range, onRange, embedded = false }: SourceViewerProps) {
  const source = useQuery(fullSourceQuery(ws, file));
  if (source.isPending) {
    return <SourceFrame label={file} embedded={embedded} />;
  }
  if (source.isError) {
    const missing = source.error instanceof ApiError && source.error.code === NO_SNAPSHOT_SOURCE;
    return (
      <SourceFrame label={file} embedded={embedded}>
        <div className="p-5">
          <Note>{missing ? 'Source not in this snapshot.' : source.error.message}</Note>
        </div>
      </SourceFrame>
    );
  }
  return (
    <Loaded
      ws={ws}
      file={file}
      lines={source.data.lines}
      range={range}
      onRange={onRange}
      embedded={embedded}
    />
  );
}

/** The pane's box, the same while it loads, fails and reads. */
function SourceFrame({
  label,
  embedded = false,
  children,
}: {
  label: string;
  embedded?: boolean;
  children?: ReactNode;
}) {
  return (
    <section
      aria-label={`Source of ${label}`}
      className={
        embedded
          ? 'flex h-full min-h-0 flex-1 min-w-0 flex-col bg-ground'
          : 'flex h-[max(360px,calc(100dvh-15rem))] min-w-0 flex-col border border-resting bg-ground'
      }
    >
      {children}
    </section>
  );
}

function Loaded({
  ws,
  file,
  lines: all,
  range,
  onRange,
  embedded = false,
}: SourceViewerProps & { lines: readonly string[] }) {
  'use no memo';
  const { graph } = useScope();
  const contract = useQuery(contractQuery(ws, file)).data;
  const item = contract?.items[0];
  const terms = item?.status === 'ok' ? item.contract : undefined;
  // Every anchored entity: a verifier bound by symbol name alone names no file until resolved. The
  // query is the one the pinned mark and the File explorer share.
  const keys = useMemo(() => anchoredKeys(graph), [graph]);
  const resolved = useQuery({ ...anchorsQuery(ws, keys), enabled: keys.length > 0 }).data;
  const check = useCheckReport(ws);
  const lines = useMemo(() => displayLines(all), [all]);
  const anchors = useMemo(
    () => sourceAnchors(file, resolved?.resolved ?? [], terms?.anchors ?? []),
    [file, resolved, terms],
  );
  const findings = useMemo(
    () => (check === undefined ? [] : sourceFindings(file, check.diagnostics)),
    [file, check],
  );
  const model = useMemo(
    () => sourceRows(lines.length, anchors, findings),
    [lines.length, anchors, findings],
  );
  const isAel = file.endsWith('.k');
  const [wrap, setWrap] = useState(() => isAel);
  useEffect(() => {
    setWrap(isAel);
  }, [isAel]);
  const aelMeta = useMemo(() => (isAel ? analyzeAelLines(lines) : undefined), [isAel, lines]);
  const navigate = useNavigate();
  const view = useLocation({ select: (l) => shellSearch.parse(l.search).view });
  const followLink = useCallback(
    (link: AelLink) => {
      if (link.kind === 'file') {
        void navigate({
          to: '/w/$ws/file/$',
          params: { ws, _splat: link.path },
          search: (prev: unknown) => ({
            ...carried(shellSearch.parse(prev)),
            tab: 'source' as const,
          }),
        });
        return;
      }
      if (graph.get(link.key) === undefined) {
        return;
      }
      navigateToEntity(navigate, {
        ws,
        key: link.key,
        place: placeForView(view),
        parse: (prev) => shellSearch.parse(prev),
      });
    },
    [navigate, ws, graph, view],
  );
  const tokens = useFileTokens(file, lines);
  const selected = range === null ? null : clampRange(range, lines.length);
  const columns = useMemo(() => widestLine(lines), [lines]);

  const scroller = useRef<HTMLDivElement>(null);
  const [paneWidth, setPaneWidth] = useState(0);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el === null) {
      return;
    }
    setPaneWidth(el.clientWidth);
    const observer = new ResizeObserver(() => setPaneWidth(el.clientWidth));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const virtualizer = useVirtualizer({
    count: model.rows.length,
    getScrollElement: () => scroller.current,
    estimateSize: (i) =>
      match(model.rows[i])
        .with({ type: 'band' }, (band) => 28 + band.anchors.length * 40)
        .with({ type: 'finding' }, (finding) => 32 * finding.findings.length)
        .otherwise(() => LINE),

    overscan: 24,
    getItemKey: (i) => {
      const row = model.rows[i];
      return row === undefined ? i : `${row.type}:${row.line}`;
    },
  });

  // Reveal the range on arrival, and when a link elsewhere names other lines of this file. What
  // the pane does itself (a line picked, a range extended) and what leaves the hash alone (a
  // theme, a mark, the Explorer's grouping) never move it; nor does the model settling (late
  // anchors, the check) once the reader has scrolled. The router restores every scrolled
  // element after a navigation renders, this pane included, so a hash change reveals again then.
  const start = selected?.start;
  /** The hash the pane itself last wrote. */
  const picked = useRef<string | undefined>(undefined);
  /** The reader has scrolled, clicked or keyed inside the pane. */
  const touched = useRef(false);
  const reveal = useRef(() => {});
  reveal.current = () => {
    const pane = scroller.current;
    if (start === undefined || pane === null) {
      return;
    }
    const index = model.rowOf[start] ?? 0;
    const at = virtualizer.getVirtualItems().find((v) => v.index === index);
    const top = pane.scrollTop;
    if (at !== undefined && at.start >= top && at.end <= top + pane.clientHeight) {
      return;
    }
    const lead = model.rows[index - 1];
    const target = lead?.type === 'band' && lead.line === start ? index - 1 : index;
    virtualizer.scrollToIndex(target, { align: 'start' });
  };
  const here = selected === null ? undefined : lineHash(selected);
  useEffect(() => {
    void start;
    if (here !== undefined && here === picked.current) {
      return;
    }
    touched.current = false;
    reveal.current();
  }, [start, here]);
  useEffect(() => {
    void model;
    if (!touched.current) {
      reveal.current();
    }
  }, [model]);
  const router = useRouter();
  useEffect(
    () =>
      router.subscribe('onRendered', (event) => {
        const to = event.toLocation.hash;
        if (event.fromLocation?.hash === to || to === picked.current) {
          return;
        }
        reveal.current();
      }),
    [router],
  );

  const pick = (line: number, event: MouseEvent) => {
    const next = clickRange(line, selected, event.shiftKey);
    picked.current = lineHash(next);
    onRange(next);
  };
  useEffect(() => {
    const pane = scroller.current;
    if (pane === null) {
      return;
    }
    const touch = () => {
      touched.current = true;
    };
    const events = ['wheel', 'pointerdown', 'keydown', 'touchstart'] as const;
    for (const eventName of events) {
      pane.addEventListener(eventName, touch, { passive: true });
    }
    return () => {
      for (const eventName of events) {
        pane.removeEventListener(eventName, touch);
      }
    };
  }, []);
  const items = virtualizer.getVirtualItems();
  return (
    <SourceFrame label={file} embedded={embedded}>
      <Toolbar
        file={file}
        lines={lines}
        selected={selected}
        wrap={wrap}
        onToggleWrap={() => setWrap((w) => !w)}
      />
      <div
        ref={scroller}
        // biome-ignore lint/a11y/noNoninteractiveTabindex: the pane scrolls by keyboard
        tabIndex={0}
        data-testid="source-pane"
        data-highlighted={tokens === undefined ? undefined : 'true'}
        className="relative min-h-0 flex-1 overflow-auto overscroll-contain focus-inset"
      >
        <div
          className="t-mono relative [tab-size:4]"
          style={{
            height: virtualizer.getTotalSize(),
            width: wrap ? '100%' : `max(100%, calc(${columns}ch + ${GUTTER + 48}px))`,
          }}
        >
          {items.map((virtualItem) => {
            const row = model.rows[virtualItem.index];
            if (row === undefined) {
              return null;
            }
            const meta = row.type === 'line' ? aelMeta?.[row.line - 1] : undefined;
            return (
              <div
                key={virtualItem.key}
                data-index={virtualItem.index}
                ref={
                  wrap || row.type !== 'line' || meta?.blockStart
                    ? virtualizer.measureElement
                    : undefined
                }
                className="absolute top-0 left-0 w-full"
                style={{ transform: `translateY(${virtualItem.start}px)` }}
              >
                <Row
                  row={row}
                  text={row.type === 'line' ? (lines[row.line - 1] ?? '') : ''}
                  tokens={row.type === 'line' ? tokens?.[row.line - 1] : undefined}
                  meta={meta}
                  wrap={wrap}
                  cover={model.cover[row.line] ?? 0}
                  selected={
                    selected !== null && row.line >= selected.start && row.line <= selected.end
                  }
                  paneWidth={paneWidth}
                  onPick={pick}
                  onLink={followLink}
                />
              </div>
            );
          })}
        </div>
      </div>
    </SourceFrame>
  );
}

// ---------------------------------------------------------------- toolbar

/** The copy-lines button's label: `Copied` right after a copy, else what a copy takes. */
function copyLinesLabel(copied: 'link' | 'lines' | undefined, selected: LineRange | null): string {
  return match({ copied, selected })
    .with({ copied: 'lines' }, () => 'Copied')
    .with({ selected: null }, () => 'Copy file')
    .otherwise(() => 'Copy lines');
}

function Toolbar({
  file,
  lines,
  selected,
  wrap,
  onToggleWrap,
}: {
  file: string;
  lines: readonly string[];
  selected: LineRange | null;
  wrap: boolean;
  onToggleWrap: () => void;
}) {
  const [copied, setCopied] = useState<'link' | 'lines'>();
  useEffect(() => {
    if (copied === undefined) {
      return;
    }
    const timer = setTimeout(() => setCopied(undefined), 1400);
    return () => clearTimeout(timer);
  }, [copied]);
  const copy = (what: 'link' | 'lines') => {
    const text =
      what === 'link'
        ? window.location.href
        : lines.slice((selected?.start ?? 1) - 1, selected?.end ?? lines.length).join('\n');
    void navigator.clipboard?.writeText(text).then(
      () => setCopied(what),
      () => {},
    );
  };
  const button =
    't-label inline-flex h-[22px] items-center px-1.5 text-secondary focus-inset hover:text-ink transition-transform duration-100 ease-out active:scale-[0.97] pointer-coarse:h-9 pointer-coarse:px-2.5';
  return (
    <div className="flex h-8 shrink-0 items-center justify-between gap-3 border-resting border-b pr-1 pl-3 pointer-coarse:h-11">
      <span className="t-mono-s min-w-0 truncate" title={file}>
        {selected === null ? '' : lineHash(selected)}
      </span>
      <span className="flex shrink-0 items-center gap-px">
        <button
          type="button"
          aria-pressed={wrap}
          className={clsx(button, wrap && 'text-ink')}
          onClick={onToggleWrap}
        >
          Wrap
        </button>
        <button type="button" className={button} onClick={() => copy('link')}>
          {copied === 'link' ? 'Copied' : 'Copy link'}
        </button>
        <button type="button" className={button} onClick={() => copy('lines')}>
          {copyLinesLabel(copied, selected)}
        </button>
      </span>
    </div>
  );
}

// ---------------------------------------------------------------- rows

interface RowProps {
  row: SourceRow;
  text: string;
  tokens: ThemedToken[] | undefined;
  meta: AelLineMeta | undefined;
  wrap: boolean;
  cover: number;
  selected: boolean;
  paneWidth: number;
  onPick: (line: number, event: MouseEvent) => void;
  onLink: (link: AelLink) => void;
}

/** The class of the rail: coral on a `forbids` target, accent inside an anchor, none otherwise. */
function railClass(on: boolean, forbid: boolean): string {
  return match({ on, forbid })
    .with({ forbid: true }, () => 'bg-forbid')
    .with({ on: true }, () => 'bg-accent')
    .otherwise(() => '');
}

/** The extent rule beside the code: inside an anchor, accent; on a `forbids` target, coral. */
function Rail({ on, forbid }: { on: boolean; forbid: boolean }) {
  return (
    <span
      aria-hidden
      className={clsx('absolute top-0 bottom-0 w-0.5', railClass(on, forbid))}
      style={{ left: GUTTER + 6 }}
    />
  );
}

function Row({
  row,
  text,
  tokens,
  meta,
  wrap,
  cover,
  selected,
  paneWidth,
  onPick,
  onLink,
}: RowProps) {
  if (row.type === 'band') {
    return <Band anchors={row.anchors} paneWidth={paneWidth} />;
  }
  if (row.type === 'finding') {
    return <Findings findings={row.findings} paneWidth={paneWidth} cover={cover > 0} />;
  }
  const bg = selected ? 'bg-selection' : 'bg-ground';
  const indent = wrap ? Math.min(20, leadingSpaces(text)) : 0;
  const links = meta?.links;
  const breaks = wrap && meta !== undefined ? structuralBreaks(tokens, text) : undefined;
  const renderToken = (token: ThemedToken) => {
    const link = links?.get(token.offset);
    if (link !== undefined) {
      return (
        <button
          key={token.offset}
          type="button"
          title={aelLinkTitle(link)}
          onClick={() => onLink(link)}
          style={tokenStyle(token)}
          className="inline cursor-pointer p-0 font-inherit underline decoration-current/40 underline-offset-2 hover:decoration-current"
        >
          {token.content}
        </button>
      );
    }
    return (
      <span key={token.offset} style={tokenStyle(token)}>
        {token.content}
      </span>
    );
  };
  let body: ReactNode;
  if (wrap && breaks !== undefined && tokens !== undefined) {
    // Group tokens into semantic sub-lines while keeping exact verbatim characters and line number.
    const segments: { indent: number; items: ThemedToken[] }[] = [{ indent, items: [] }];
    for (const [i, token] of tokens.entries()) {
      const nextIndent = breaks.get(i);
      if (nextIndent === undefined) {
        segments.at(-1)?.items.push(token);
      } else {
        // Trim trailing whitespace-only token before the visual break.
        const cur = segments.at(-1)?.items;
        if (cur !== undefined && cur.length > 0 && /^\s+$/.test(cur.at(-1)?.content ?? '')) {
          cur.pop();
        }
        segments.push({ indent: nextIndent, items: [token] });
      }
    }
    body = (
      <span className="flex min-w-0 flex-1 flex-col pr-4 pl-4">
        {segments.map((seg, idx) => (
          <span
            key={seg.items[0]?.offset ?? idx}
            className="block whitespace-pre-wrap break-words leading-5"
            style={
              idx === 0
                ? { paddingLeft: `${seg.indent + 2}ch`, textIndent: `-${seg.indent + 2}ch` }
                : { paddingLeft: `${seg.indent + 2}ch`, textIndent: '-2ch' }
            }
          >
            {seg.items.map(renderToken)}
          </span>
        ))}
      </span>
    );
  } else {
    const content = tokens?.map(renderToken) ?? text;
    body = wrap ? (
      <span className="min-w-0 flex-1 pr-4 pl-4">
        <span
          className="block whitespace-pre-wrap break-words leading-5"
          style={{ paddingLeft: `${indent + 2}ch`, textIndent: `-${indent + 2}ch` }}
        >
          {content}
        </span>
      </span>
    ) : (
      <span className="whitespace-pre pr-6 pl-4">{content}</span>
    );
  }
  return (
    <div
      data-line={row.line}
      data-selected={selected || undefined}
      className={clsx(
        'relative flex',
        wrap ? 'min-h-5' : 'h-5',
        selected && 'bg-selection',
        meta?.blockStart === true && 'mt-1.5 border-resting/50 border-t pt-1.5',
      )}
    >
      <button
        type="button"
        tabIndex={-1}
        aria-label={`Line ${row.line}`}
        onClick={(e) => onPick(row.line, e)}
        className={clsx(
          't-mono-s sticky left-0 z-[1] h-5 shrink-0 select-none pr-3 text-right leading-5 hover:text-ink',
          bg,
          selected ? 'text-ink' : 'text-tertiary',
        )}
        style={{ width: GUTTER }}
      >
        {row.line}
      </button>
      <Rail on={cover > 0} forbid={meta?.forbid === true} />
      {body}
    </div>
  );
}

/** The anchors that start on the next line: whose, how bound, what for. */
function Band({ anchors, paneWidth }: { anchors: readonly SourceAnchor[]; paneWidth: number }) {
  return (
    <div className="relative border-resting border-t pt-2 pb-1">
      <Rail on forbid={false} />
      <ul
        className="sticky left-0 flex flex-col gap-1.5 pr-4"
        style={{ width: paneWidth > 0 ? paneWidth : undefined, paddingLeft: GUTTER + 16 }}
      >
        {anchors.map((anchor) => (
          <li
            key={`${anchor.entity} ${anchor.symbol}`}
            data-anchor={anchor.symbol}
            data-anchor-kind={anchor.kind}
            className="flex min-w-0 flex-col font-sans"
          >
            <span className="flex min-w-0 flex-wrap items-baseline gap-x-2 gap-y-0.5">
              <span className="t-caps text-secondary">{KIND_LABEL[anchor.kind]}</span>
              <Ref entityKey={anchor.entity} />
              <span className="t-mono-s min-w-0 truncate" title={anchor.symbol}>
                {anchor.symbol}
              </span>
              {anchor.pinned !== undefined && <Stamp tone="inherited">pinned</Stamp>}
              {anchor.dirty && <Stamp tone="direct">dirty</Stamp>}
            </span>
            {anchor.purpose !== undefined && (
              <span className="t-body max-w-[72ch] text-secondary">{anchor.purpose}</span>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}

/** The check's findings on the line above. */
function Findings({
  findings,
  paneWidth,
  cover,
}: {
  findings: readonly SourceFinding[];
  paneWidth: number;
  cover: boolean;
}) {
  return (
    <div className="relative py-1">
      <Rail on={cover} forbid={false} />
      <ul
        className="sticky left-0 flex flex-col gap-1 pr-4"
        style={{ width: paneWidth > 0 ? paneWidth : undefined, paddingLeft: GUTTER + 16 }}
      >
        {findings.map((finding, i) => (
          <li
            // biome-ignore lint/suspicious/noArrayIndexKey: findings on one line have no identity
            key={i}
            data-finding={finding.severity}
            className="flex min-w-0 flex-wrap items-baseline gap-x-2 gap-y-0.5 font-sans"
          >
            <RuleMark rule={finding.rule} severity={finding.severity} />
            <span className="t-body min-w-0 text-ink">{finding.message}</span>
            {finding.entity !== undefined && <Ref entityKey={finding.entity} />}
          </li>
        ))}
      </ul>
    </div>
  );
}
