// Spotlight: highlight chosen words or patterns in entry titles, excerpts
// and articles. Rules higher in the list win where matches overlap.

import { type SpotRule, spotRules } from "./prefs";

/** The palette offered for rules. */
export const SPOT_COLORS = [
  "#f59e0b",
  "#ef4444",
  "#ec4899",
  "#a855f7",
  "#6366f1",
  "#0ea5e9",
  "#14b8a6",
  "#22c55e",
  "#84cc16",
  "#78716c",
] as const;

export function newRule(color: string = SPOT_COLORS[0]): SpotRule {
  return { enabled: true, pattern: "", regex: false, caseSensitive: false, color };
}

const HEX = /^#[0-9a-f]{6}$/i;
/** Most matches one rule marks in one text (a runaway pattern stays cheap). */
const MAX_MATCHES = 500;

function escapeRegExp(s: string): string {
  return s.replace(/[\\^$.*+?()[\]{}|/-]/g, "\\$&");
}

/** Why a rule's pattern is invalid (the browser's message), or undefined. */
export function ruleError(rule: SpotRule): string | undefined {
  if (!rule.regex || !rule.pattern) return undefined;
  try {
    new RegExp(rule.pattern, "gu");
    return undefined;
  } catch (e) {
    return e instanceof Error ? e.message : String(e);
  }
}

export interface Compiled {
  re: RegExp;
  color: string;
}

/** The usable rules as regular expressions, in priority order. */
export function compileRules(rules: readonly SpotRule[]): Compiled[] {
  const out: Compiled[] = [];
  for (const r of rules) {
    const pattern = r.regex ? r.pattern : r.pattern.trim();
    if (!r.enabled || !pattern || ruleError(r)) continue;
    out.push({
      re: new RegExp(r.regex ? pattern : escapeRegExp(pattern), r.caseSensitive ? "gu" : "giu"),
      color: HEX.test(r.color) ? r.color : SPOT_COLORS[0],
    });
  }
  return out;
}

export interface Segment {
  text: string;
  color?: string;
}

/** Splits `text` into plain and highlighted pieces. */
export function segments(compiled: readonly Compiled[], text: string): Segment[] {
  if (compiled.length === 0 || !text) return [{ text }];
  const marks: (string | undefined)[] = new Array(text.length);
  for (const { re, color } of compiled) {
    re.lastIndex = 0;
    let count = 0;
    for (let m = re.exec(text); m && count < MAX_MATCHES; m = re.exec(text), count++) {
      if (m[0].length === 0) {
        re.lastIndex++;
        continue;
      }
      for (let i = m.index; i < m.index + m[0].length; i++) marks[i] ??= color;
    }
  }
  const out: Segment[] = [];
  let start = 0;
  for (let i = 1; i <= text.length; i++) {
    if (i === text.length || marks[i] !== marks[start]) {
      const color = marks[start];
      out.push(color ? { text: text.slice(start, i), color } : { text: text.slice(start, i) });
      start = i;
    }
  }
  return out;
}

let cache: { rules: readonly SpotRule[]; compiled: Compiled[] } | undefined;

/** The current rules, compiled (reactive: reads the preference). */
export function currentRules(): Compiled[] {
  const rules = spotRules();
  if (cache?.rules !== rules) cache = { rules, compiled: compileRules(rules) };
  return cache.compiled;
}

const SKIP = new Set(["SCRIPT", "STYLE", "CODE", "PRE", "MARK", "TEXTAREA"]);

/** Wraps matches in the text under `root` in `<mark class="spot">`. */
export function highlightDom(compiled: readonly Compiled[], root: Element): void {
  if (compiled.length === 0) return;
  const doc = root.ownerDocument;
  const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode: (node) => {
      for (let el = node.parentElement; el && el !== root; el = el.parentElement)
        if (SKIP.has(el.tagName)) return NodeFilter.FILTER_REJECT;
      return NodeFilter.FILTER_ACCEPT;
    },
  });
  const texts: Text[] = [];
  for (let n = walker.nextNode(); n; n = walker.nextNode()) texts.push(n as Text);
  for (const node of texts) {
    const parts = segments(compiled, node.data);
    if (parts.length === 1 && !parts[0]?.color) continue;
    const frag = doc.createDocumentFragment();
    for (const p of parts) {
      if (!p.color) {
        frag.append(p.text);
        continue;
      }
      const mark = doc.createElement("mark");
      mark.className = "spot";
      mark.style.setProperty("--spot", p.color);
      mark.textContent = p.text;
      frag.append(mark);
    }
    node.replaceWith(frag);
  }
}
