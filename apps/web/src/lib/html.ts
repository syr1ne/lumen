// Text that goes into innerHTML next to sanitised feed HTML must be escaped.

/** Escapes text for use inside HTML. */
export function escapeHtml(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

/** Plain text as one HTML paragraph. */
export function textParagraph(text: string): string {
  return `<p>${escapeHtml(text)}</p>`;
}

const SAFE_SCHEMES = new Set(["http:", "https:", "mailto:"]);

/**
 * A feed's link, if it's safe to put in `href` or open: absolute http(s) or
 * mailto only, so a `javascript:` link from a feed never runs.
 */
export function safeUrl(url: string | null | undefined): string | undefined {
  if (!url) return undefined;
  try {
    const u = new URL(url);
    return SAFE_SCHEMES.has(u.protocol) ? u.href : undefined;
  } catch {
    return undefined;
  }
}
