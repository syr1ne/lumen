// A quote as a picture in the current theme's colours, downloaded as PNG
// (the selection toolbar's "Quote card"). Loaded on first use.

import { toast } from "../../components/Toasts";
import { t } from "../../i18n";

/** Splits `text` into lines no wider than `max` (by `measure`), at most `limit` lines. */
export function wrapLines(text: string, max: number, measure: (s: string) => number, limit = 18): string[] {
  const lines: string[] = [];
  for (const para of text.split(/\n+/)) {
    let line = "";
    for (const word of para.split(/\s+/).filter(Boolean)) {
      const next = line ? `${line} ${word}` : word;
      if (line && measure(next) > max) {
        lines.push(line);
        line = word;
      } else line = next;
    }
    if (line) lines.push(line);
  }
  if (lines.length <= limit) return lines;
  return [...lines.slice(0, limit - 1), `${lines[limit - 1] ?? ""}…`];
}

export async function saveQuoteCard(quote: string, source: string): Promise<void> {
  const css = getComputedStyle(document.documentElement);
  const color = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback;
  const bg = color("--bg", "#fcfbf8");
  const ink = color("--fg", "#1c1b19");
  const muted = color("--muted", "#6f6a61");
  const accent = color("--accent", "#c2410c");
  const reading = color("--reading", "Georgia, serif");
  const mono = color("--mono", "ui-monospace, monospace");

  const canvas = document.createElement("canvas");
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error(t("reader.quote_card_failed"));
  const width = 1080;
  const pad = 96;
  const lineHeight = 58;
  ctx.font = `40px ${reading}`;
  const lines = wrapLines(quote, width - 2 * pad, (s) => ctx.measureText(s).width);
  const height = pad * 2 + lines.length * lineHeight + 90;
  canvas.width = width;
  canvas.height = height;
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, width, height);
  // The grid design's hairline frame and accent rule.
  ctx.strokeStyle = muted;
  ctx.globalAlpha = 0.35;
  ctx.strokeRect(24.5, 24.5, width - 49, height - 49);
  ctx.globalAlpha = 1;
  ctx.fillStyle = accent;
  ctx.fillRect(pad - 28, pad, 3, lines.length * lineHeight);
  ctx.fillStyle = ink;
  ctx.font = `40px ${reading}`;
  lines.forEach((l, i) => {
    ctx.fillText(l, pad, pad + 40 + i * lineHeight);
  });
  ctx.fillStyle = muted;
  ctx.font = `500 22px ${mono}`;
  ctx.fillText(`— ${source}`.toUpperCase(), pad, height - pad + 10, width - 2 * pad);

  const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
  if (!blob) throw new Error(t("reader.quote_card_failed"));
  const href = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = href;
  a.download = "lumen-quote.png";
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(href), 10_000);
  toast({ title: t("reader.quote_card_saved") });
}
