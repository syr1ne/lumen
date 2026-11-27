// Code colouring for code blocks in articles. Loaded only when an article
// has a `<pre>`. Language-agnostic on purpose (comments, strings, numbers,
// keywords, calls): good enough for articles and tiny to ship. It builds DOM
// nodes with classes, so it needs no inline styles, scripts or eval (CSP).

const KEYWORDS = new Set(
  (
    "as async await break case catch class const continue def default defer do elif else enum except " +
    "export extends false final finally fn for from func function go if impl import in interface is " +
    "lambda let loop match mod mut new nil None not null of or and package pass pub raise return self " +
    "Self static struct super switch this throw trait true True False try type typeof undefined use val " +
    "var void where while with yield"
  ).split(" "),
);

/** Languages whose comments start with `#`. */
const HASH_LANGS =
  /\b(?:language|lang)-(?:python|py|shell|bash|sh|zsh|ruby|rb|yaml|yml|toml|perl|r|elixir|makefile|dockerfile|nix)\b/;

export type TokenKind = "c" | "s" | "n" | "k" | "f";
export type Token = string | { kind: TokenKind; text: string };

const isWordStart = (c: string) => /[\p{L}_]/u.test(c);
const isWord = (c: string) => /[\p{L}\p{N}_]/u.test(c);

/** Splits code into plain text and coloured tokens. */
export function tokenize(code: string, hashComments: boolean): Token[] {
  const out: Token[] = [];
  let plain = "";
  const push = (kind: TokenKind, text: string) => {
    if (plain) out.push(plain);
    plain = "";
    out.push({ kind, text });
  };
  let i = 0;
  while (i < code.length) {
    const c = code[i] as string;
    const next = code[i + 1];
    // Comments.
    if ((c === "/" && next === "/") || (hashComments && c === "#")) {
      const nl = code.indexOf("\n", i);
      const end = nl < 0 ? code.length : nl;
      push("c", code.slice(i, end));
      i = end;
      continue;
    }
    if (c === "/" && next === "*") {
      const close = code.indexOf("*/", i + 2);
      const end = close < 0 ? code.length : close + 2;
      push("c", code.slice(i, end));
      i = end;
      continue;
    }
    // Strings (to the closing quote or the end of the line).
    if (c === '"' || c === "'" || c === "`") {
      let end = i + 1;
      while (end < code.length && code[end] !== c && code[end] !== "\n") {
        if (code[end] === "\\") end++;
        end++;
      }
      end = Math.min(end + 1, code.length);
      push("s", code.slice(i, end));
      i = end;
      continue;
    }
    // Numbers (not inside a word).
    if (/[0-9]/.test(c) && (i === 0 || !isWord(code[i - 1] as string))) {
      let end = i;
      while (end < code.length && /[\w.]/.test(code[end] as string)) end++;
      push("n", code.slice(i, end));
      i = end;
      continue;
    }
    // Words: keywords and calls.
    if (isWordStart(c)) {
      let end = i;
      while (end < code.length && isWord(code[end] as string)) end++;
      const word = code.slice(i, end);
      if (KEYWORDS.has(word)) push("k", word);
      else if (code[end] === "(") push("f", word);
      else plain += word;
      i = end;
      continue;
    }
    plain += c;
    i++;
  }
  if (plain) out.push(plain);
  return out;
}

/** The biggest block coloured (longer ones stay plain). */
const MAX_CODE = 200_000;

/** Colours every plain code block under `root` (once each). */
export function highlightCode(root: ParentNode): void {
  for (const pre of root.querySelectorAll("pre")) {
    if (pre.hasAttribute("data-hl")) continue;
    const target = pre.querySelector("code") ?? pre;
    // Leave blocks with markup (links, Spotlight marks, a site's own colours) alone.
    if (target.children.length > 0) continue;
    const text = target.textContent ?? "";
    if (!text.trim() || text.length > MAX_CODE) continue;
    const classes = `${pre.className} ${target.className}`.toLowerCase();
    const hash =
      HASH_LANGS.test(classes) || text.startsWith("#!") || (text.split("\n", 1)[0] ?? "").startsWith("$ ");
    const doc = pre.ownerDocument;
    const frag = doc.createDocumentFragment();
    for (const tok of tokenize(text, hash)) {
      if (typeof tok === "string") frag.append(tok);
      else {
        const span = doc.createElement("span");
        span.className = `tok-${tok.kind}`;
        span.textContent = tok.text;
        frag.append(span);
      }
    }
    target.replaceChildren(frag);
    pre.setAttribute("data-hl", "");
  }
}
