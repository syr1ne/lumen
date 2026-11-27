// Text that goes into innerHTML next to sanitised feed HTML must be escaped.

/** Escapes text for use inside HTML. */
export function escapeHtml(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

/** Plain text as one HTML paragraph. */
export function textParagraph(text: string): string {
  return `<p>${escapeHtml(text)}</p>`;
}
