// The text of one source line: its tokens, the references of an `.ael` line as links, and the soft
// wrap that breaks a long KCL construct at its parts. The source viewer and the declaration share it.
import type { ThemedToken } from '@pierre/highlights/core';
import { useNavigate } from '@tanstack/react-router';
import { useCallback } from 'react';
import { layerOf, parseKey } from '../ael/keys';
import { carried, shellSearch } from '../ael/search';
import { useScope } from '../atoms';
import type { AelLineMeta, AelLink } from './aelHighlight';
import { leadingSpaces, structuralBreaks } from './aelHighlight';
import { tokenStyle } from './SourceSnippet';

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

/** Follows a link of an `.ael` line: a file opens its source, an entity of the graph goes to `onEntity`. */
export function useFollowLink(ws: string, onEntity: (key: string) => void) {
  const { graph } = useScope();
  const navigate = useNavigate();
  return useCallback(
    (link: AelLink) => {
      if (link.kind === 'entity') {
        if (graph.get(link.key) !== undefined) {
          onEntity(link.key);
        }
        return;
      }
      void navigate({
        to: '/w/$ws/file/$',
        params: { ws, _splat: link.path },
        search: (prev: unknown) => ({
          ...carried(shellSearch.parse(prev)),
          tab: 'source' as const,
        }),
      });
    },
    [navigate, ws, graph, onEntity],
  );
}

interface LineProps {
  tokens: readonly ThemedToken[] | undefined;
  meta: AelLineMeta | undefined;
  onLink: (link: AelLink) => void;
}

export function LineTokens({ tokens = [], meta, onLink }: LineProps) {
  return tokens.map((token) => {
    const link = meta?.links.get(token.offset);
    return link === undefined ? (
      <span key={token.offset} style={tokenStyle(token)}>
        {token.content}
      </span>
    ) : (
      <button
        key={token.offset}
        type="button"
        title={aelLinkTitle(link)}
        onClick={() => onLink(link)}
        style={tokenStyle(token)}
        className="inline cursor-pointer p-0 underline decoration-current/40 underline-offset-2 hover:decoration-current"
      >
        {token.content}
      </button>
    );
  });
}

/** The line in blocks, each with a hanging indent. The characters stay verbatim. */
export function WrappedLine({ text, tokens, meta, onLink }: LineProps & { text: string }) {
  const indent = Math.min(20, leadingSpaces(text));
  const breaks = meta === undefined ? undefined : structuralBreaks(tokens, text);
  if (breaks === undefined || tokens === undefined) {
    return (
      <span
        className="block whitespace-pre-wrap break-words"
        style={{ paddingLeft: `${indent + 2}ch`, textIndent: `-${indent + 2}ch` }}
      >
        {tokens === undefined ? text : <LineTokens tokens={tokens} meta={meta} onLink={onLink} />}
      </span>
    );
  }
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
  return segments.map((seg, idx) => (
    <span
      key={seg.items[0]?.offset ?? idx}
      className="block whitespace-pre-wrap break-words"
      style={{
        paddingLeft: `${seg.indent + 2}ch`,
        // The first block's own spaces indent it.
        textIndent: idx === 0 ? `-${seg.indent + 2}ch` : '-2ch',
      }}
    >
      <LineTokens tokens={seg.items} meta={meta} onLink={onLink} />
    </span>
  ));
}
