// CLI Markdown as the agent receives it, typeset: the blocks `parseMarkdown` reads from the CLI's
// Markdown, in its order and words. Tokens that resolve become links: graph keys open their
// page, files the envelope grounds open their edit contract. Badges are stamps.
// Unrecognised lines render verbatim.
import { Link } from '@tanstack/react-router';
import type { ReactNode } from 'react';
import { Fragment } from 'react';
import { parseKey } from '../ael/keys';
import { carried, shellSearch } from '../ael/search';
import type { StampTone } from '../atoms';
import { FileLink, PAIR, PAIR_LABEL, PAIRS, Path, Stamp, useScope } from '../atoms';
import { SourceLines } from '../document/SourceSnippet';
import type { MarkdownBlock, Span } from './markdown';
import { locationOf, markdownSections, parseMarkdown, parseSpans } from './markdown';

interface MarkdownViewProps {
  markdown: string;
  /** Workspace files the Markdown may link (anchors, snippets, drift findings). */
  files: ReadonlySet<string>;
}

export function MarkdownView({ markdown, files }: MarkdownViewProps) {
  const sections = markdownSections(parseMarkdown(markdown));
  return (
    <div className={`${PAIRS} flex flex-col gap-6`}>
      {sections.map((section) => (
        // `##` titles are unique in a report; the untitled head comes first.
        <section
          key={section.title ?? ''}
          className={`flex flex-col gap-1.5 ${section.title === null ? '' : 'border-resting border-t pt-3'}`}
        >
          {section.title !== null && <h2 className="t-caps">{section.title}</h2>}
          <Blocks blocks={section.blocks} files={files} />
        </section>
      ))}
    </div>
  );
}

function Blocks({
  blocks,
  files,
}: {
  blocks: readonly MarkdownBlock[];
  files: ReadonlySet<string>;
}) {
  const out: ReactNode[] = [];
  let snippetAt: { file: string; start: number } | undefined;
  blocks.forEach((block, i) => {
    const key = i;
    switch (block.kind) {
      case 'blank':
        return;
      case 'heading': {
        // `#### `anchor` (`file:12-40`)`: the location of the snippet below.
        const loc = parseSpans(block.text)
          .flatMap((s) => (s.kind === 'code' ? [locationOf(s.text)] : []))
          .find((l) => l !== null);
        snippetAt = loc === undefined || loc === null ? undefined : loc;
        const cls = headingClass(block.level);
        out.push(
          <MarkdownHeading key={key} level={block.level} className={cls}>
            <Spans text={block.text} files={files} />
          </MarkdownHeading>,
        );
        return;
      }
      case 'field':
        out.push(
          <p key={key} className={`${PAIR} @min-[480px]:items-baseline`}>
            <span className={`t-label ${PAIR_LABEL}`}>{block.label}</span>
            <span className="t-body min-w-0">
              <Spans text={block.text} files={files} />
            </span>
          </p>,
        );
        return;
      case 'item':
        out.push(
          <p key={key} className="t-body flex gap-2" style={{ paddingLeft: block.depth * 18 }}>
            {block.depth === 0 ? (
              <span aria-hidden className="text-tertiary">
                –
              </span>
            ) : (
              <span aria-hidden className="mt-[9px] size-[3px] shrink-0 bg-tertiary" />
            )}
            <span className="min-w-0">
              <Spans text={block.text} files={files} />
            </span>
          </p>,
        );
        return;
      case 'code': {
        const lines = block.body.split('\n');
        out.push(
          <div key={key} className="bg-panel px-3 py-2">
            {snippetAt !== undefined ? (
              <SourceLines file={snippetAt.file} start={snippetAt.start} lines={lines} />
            ) : (
              <pre className="t-mono-s overflow-x-auto whitespace-pre">{block.body}</pre>
            )}
          </div>,
        );
        snippetAt = undefined;
        return;
      }
      case 'note':
        out.push(
          <p key={key} className="t-note">
            <Spans text={block.text} files={files} />
          </p>,
        );
        return;
      case 'quote':
        out.push(
          <p key={key} className="t-body border-ink border-l-[3px] pl-3">
            <Spans text={block.text} files={files} />
          </p>,
        );
        return;
      case 'text':
        out.push(
          <p key={key} className="t-body whitespace-pre-wrap">
            <Spans text={block.text} files={files} />
          </p>,
        );
    }
  });
  return <>{out}</>;
}

/** A heading of the payload, one level under the page's own (`#` is an h2 here). */
function MarkdownHeading({
  level,
  className,
  children,
}: {
  level: 1 | 2 | 3 | 4;
  className: string;
  children: ReactNode;
}) {
  if (level === 1) {
    return <h2 className={className}>{children}</h2>;
  }
  if (level === 2) {
    return <h3 className={className}>{children}</h3>;
  }
  if (level === 3) {
    return <h4 className={className}>{children}</h4>;
  }
  return <h5 className={className}>{children}</h5>;
}

function headingClass(level: number): string {
  if (level === 1) {
    return 't-subtitle';
  }
  if (level === 3) {
    return 't-label pt-2';
  }
  return 't-mono-s pt-1';
}

const BADGE_TONE: [RegExp, StampTone][] = [
  [/^PINNED/, 'inherited'],
  [/^(UNRESOLVED|TRUNCATED)/, 'forbidden'],
];

function Badge({ text }: { text: string }) {
  const inner = text.replace(/^\[|\]$/g, '');
  const tone = BADGE_TONE.find(([re]) => re.test(inner))?.[1] ?? 'direct';
  return <Stamp tone={tone}>{inner.toLowerCase()}</Stamp>;
}

function Spans({ text, files }: { text: string; files: ReadonlySet<string> }) {
  return (
    <>
      {parseSpans(text).map((span, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: spans of one line, in order
        <Fragment key={i}>
          <SpanView span={span} files={files} />
        </Fragment>
      ))}
    </>
  );
}

function SpanView({ span, files }: { span: Span; files: ReadonlySet<string> }) {
  switch (span.kind) {
    case 'text':
      return <>{span.text.replaceAll(' \u00b7 ', ', ')}</>;
    case 'strong':
      // `**`path`**`: the diff bolds code spans (drift files), so the inside is spans too.
      return (
        <strong className="t-strong">
          <Spans text={span.text} files={files} />
        </strong>
      );
    case 'em':
      return <em>{span.text}</em>;
    case 'badge':
      return <Badge text={span.text} />;
    case 'code':
      return <CodeToken text={span.text} files={files} />;
  }
}

/** A code span: a graph key, a grounded file or location, or plain mono. */
function CodeToken({ text, files }: { text: string; files: ReadonlySet<string> }) {
  const { graph } = useScope();
  if (parseKey(text) !== null && graph.get(text) !== undefined) {
    return <KeyLink entityKey={text} />;
  }
  const loc = locationOf(text);
  if (loc !== null && files.has(loc.file)) {
    return (
      <FileLink
        path={loc.file}
        suffix={`:${loc.start === loc.end ? loc.start : `${loc.start}-${loc.end}`}`}
        className="t-mono"
      />
    );
  }
  const file = text.startsWith('file:') ? text.slice(5) : text;
  if (files.has(file)) {
    return <FileLink path={file} className="t-mono" />;
  }
  return <Path path={text} soft className="t-mono" />;
}

/** A key as the CLI prints it, linked to its page. */
function KeyLink({ entityKey }: { entityKey: string }) {
  const { ws, links } = useScope();
  const cls = 't-mono underline decoration-accent decoration-1 underline-offset-[3px]';
  if (links === 'inert') {
    return <span className={cls}>{entityKey}</span>;
  }
  return (
    <Link
      to="/w/$ws/e/$key"
      params={{ ws, key: entityKey }}
      search={(prev) => carried(shellSearch.parse(prev))}
      className={cls}
    >
      {entityKey}
    </Link>
  );
}
