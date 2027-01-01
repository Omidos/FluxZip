import { createElement, Fragment, useMemo, useState, type ReactNode } from "react";
import MarkdownIt, { type Token } from "markdown-it";
import "./markdown-preview.css";
import {TextSource} from "./TextSource";

// Parse offline with raw HTML disabled. React renders the small allowlist below;
// we never insert parser HTML, forward arbitrary attributes, or create href/src.
const parser = new MarkdownIt({ html: false, linkify: true, typographer: false, maxNesting: 20 });
const MAX_SOURCE = 512 * 1024;
const MAX_TOKENS = 30_000;

const BLOCKS = new Set(["p", "h1", "h2", "h3", "h4", "h5", "h6", "blockquote", "ul", "ol", "li", "table", "thead", "tbody", "tr", "th", "td", "em", "strong", "s"]);

type Labels = { image: string; link: string; checked: string; unchecked: string };
const labels = (sv: boolean): Labels => sv
  ? { image: "Bild visas inte", link: "Länk (öppnas inte)", checked: "Avklarad", unchecked: "Ej avklarad" }
  : { image: "Image not loaded", link: "Link (not opened)", checked: "Completed", unchecked: "Not completed" };

function renderTokens(tokens: readonly Token[], l: Labels): ReactNode {
  let cursor = 0;
  function level(): ReactNode[] {
    const nodes: ReactNode[] = [];
    while (cursor < tokens.length) {
      const i = cursor++;
      const t = tokens[i];
      if (t.nesting === -1) return nodes;
      if (t.nesting === 1) {
        const children = level();
        if (t.hidden) {
          nodes.push(<Fragment key={i}>{children}</Fragment>);
        } else if (t.type === "link_open") {
          const destination = String(t.attrGet("href") ?? "");
          nodes.push(<span key={i} className="md-inert-link" title={destination} aria-label={`${l.link}: ${destination}`}>{children}</span>);
        } else if (BLOCKS.has(t.tag)) {
          const attrs: { key: number; start?: number; style?: { textAlign: "left" | "right" | "center" } } = { key: i };
          if (t.tag === "ol") {
            const start = Number(t.attrGet("start") ?? "1");
            if (Number.isSafeInteger(start) && start >= 0) attrs.start = start;
          }
          if (t.tag === "th" || t.tag === "td") {
            const match = /^text-align:(left|right|center);?$/.exec(String(t.attrGet("style") ?? ""));
            if (match) attrs.style = { textAlign: match[1] as "left" | "right" | "center" };
          }
          nodes.push(createElement(t.tag, attrs, children));
        } else {
          nodes.push(<Fragment key={i}>{children}</Fragment>);
        }
        continue;
      }
      if (t.type === "inline") {
        const children = t.children ?? [];
        // GFM task lists: only an unescaped marker at the beginning of a list
        // item's first paragraph, not ordinary bracket text or a code block.
        const marker = tokens[i - 2]?.type === "list_item_open" && tokens[i - 1]?.type === "paragraph_open"
          ? /^\[([ xX])\][ \t]+/.exec(t.content) : null;
        const first = children[0];
        if (marker && first?.type === "text" && first.content.startsWith(marker[0])) {
          const done = marker[1].toLowerCase() === "x";
          const remainder = { ...first, content: first.content.slice(marker[0].length) } as Token;
          nodes.push(<Fragment key={i}><span className="md-task" role="checkbox" aria-checked={done} aria-disabled="true" aria-label={done ? l.checked : l.unchecked}>{done ? "☑" : "☐"}</span>{renderTokens([remainder, ...children.slice(1)], l)}</Fragment>);
        } else nodes.push(<Fragment key={i}>{renderTokens(children, l)}</Fragment>);
        continue;
      }
      switch (t.type) {
        case "text": case "html_inline": case "html_block": nodes.push(t.content); break;
        case "softbreak": nodes.push("\n"); break;
        case "hardbreak": nodes.push(<br key={i}/>); break;
        case "hr": nodes.push(<hr key={i}/>); break;
        case "code_inline": nodes.push(<code key={i}>{t.content}</code>); break;
        case "code_block": case "fence": nodes.push(<pre key={i}><code>{t.content}</code></pre>); break;
        case "image": nodes.push(<span key={i} className="md-image-placeholder">[{l.image}: {t.content || "—"}]</span>); break;
        default: if (t.content) nodes.push(t.content);
      }
    }
    return nodes;
  }
  return level();
}

function parseBounded(source: string): Token[] | null {
  if (source.length > MAX_SOURCE) return null;
  const tokens = parser.parse(source, {});
  let count = 0;
  const pending = [tokens];
  while (pending.length) {
    const group = pending.pop()!;
    count += group.length;
    if (count > MAX_TOKENS) return null;
    for (const token of group) if (token.children?.length) pending.push(token.children);
  }
  return tokens;
}

/** Exported for independent render/security tests. Returns null on safety limit. */
export function MarkdownDocument({ source, sv }: { source: string; sv: boolean }) {
  const tokens = parseBounded(source);
  return tokens ? <article className="md-document">{renderTokens(tokens, labels(sv))}</article> : null;
}

export function MarkdownPreview({ source, sv }: { source: string; sv: boolean }) {
  const [raw, setRaw] = useState(false);
  const rendered = useMemo(() => {
    try {
      const tokens = parseBounded(source);
      return tokens ? renderTokens(tokens, labels(sv)) : null;
    } catch { return null; }
  }, [source, sv]);
  return <section className="markdown-preview">
    <div className="markdown-mode" role="group" aria-label={sv ? "Markdown-vy" : "Markdown view"}>
      <button type="button" className="btn small secondary" disabled={rendered === null} aria-pressed={!raw && rendered !== null} onClick={() => setRaw(false)}>{sv ? "Förhandsvisa" : "Preview"}</button>
      <button type="button" className="btn small secondary" aria-pressed={raw || rendered === null} onClick={() => setRaw(true)}>{sv ? "Källtext" : "Source"}</button>
      <span>{rendered === null ? (sv ? "Kan inte formateras säkert. Visar källtext." : "Cannot format safely. Showing source.") : (sv ? "Länkar och bilder öppnas inte automatiskt." : "Links and images are not opened automatically.")}</span>
    </div>
    {raw || rendered === null ? <TextSource source={source} sv={sv} className="markdown-source"/> : <article className="md-document" tabIndex={0}>{rendered}</article>}
  </section>;
}
