// What the reader's toolbar cells and their commands do with an entry:
// copy its link or title, share it, print it, open its pictures. The
// toolbar, the commands and quick look all run these.

import type { EntrySummary } from "../../api/client";
import type { MenuSpec } from "../../components/Menu";
import { toast } from "../../components/Toasts";
import { t } from "../../i18n";
import { safeUrl } from "../../lib/html";
import { articleSlides } from "../media/article";
import { openLightbox, pictureSlides, type Slide } from "../media/gallery";
import { copyLink, shareLink } from "../media/share";
import { markdownLink } from "./extras";

export type CopyWhat = "link" | "title" | "title_link" | "markdown";

const titleOf = (e: Pick<EntrySummary, "title">) => e.title?.trim() || t("entry.untitled");

/** Copies the entry's link, title, both, or a Markdown link; says so once copied. */
export async function copyEntry(e: Pick<EntrySummary, "title" | "url">, what: CopyWhat): Promise<void> {
  const url = safeUrl(e.url);
  if (what !== "title" && !url) {
    toast({ title: t("reader.no_link") });
    return;
  }
  const title = titleOf(e);
  switch (what) {
    case "link":
      return copyLink(url as string, t("media.link_copied"));
    case "title":
      return copyLink(title, t("reader.title_copied"));
    case "title_link":
      return copyLink(`${title}\n${url}`, t("reader.copied"));
    case "markdown":
      return copyLink(markdownLink(title, url as string), t("reader.copied"));
  }
}

/** The copy cell's menu. */
export function copyMenu(e: Pick<EntrySummary, "title" | "url">): MenuSpec {
  const hasUrl = !!safeUrl(e.url);
  const item = (label: string, what: CopyWhat) => ({
    label,
    icon: what === "title" ? ("text" as const) : ("link" as const),
    disabled: what !== "title" && !hasUrl,
    run: () => void copyEntry(e, what),
  });
  return {
    label: t("reader.copy"),
    items: [
      item(t("command.copy_link"), "link"),
      item(t("command.copy_title"), "title"),
      item(t("command.copy_title_link"), "title_link"),
      item(t("command.copy_markdown"), "markdown"),
    ],
  };
}

/** The system share sheet, or copying the link where there is none. */
export async function shareEntry(e: Pick<EntrySummary, "title" | "url">): Promise<void> {
  const url = safeUrl(e.url);
  if (!url) {
    toast({ title: t("reader.no_link") });
    return;
  }
  await shareLink(url, titleOf(e));
}

/**
 * Prints the open article (or saves it as PDF from the print dialog). The
 * print stylesheet (styles/reader.css) leaves only the article on paper;
 * `data-printing` marks which one when quick look is open too.
 */
export function printArticle(article: HTMLElement | null | undefined): void {
  if (!article) {
    toast({ title: t("command.select_entry_first") });
    return;
  }
  const done = () => {
    for (const el of document.querySelectorAll("[data-printing]")) el.removeAttribute("data-printing");
  };
  done();
  article.setAttribute("data-printing", "");
  document.documentElement.setAttribute("data-printing", "");
  // The marks only matter on paper; they go once the dialog closes.
  window.addEventListener("afterprint", done, { once: true });
  window.print();
}

/**
 * Every picture of an entry: the article's own (in order, without tracking
 * pixels), then its media items that the article doesn't show.
 */
export function entrySlides(body: HTMLElement | undefined, entry: EntrySummary): Slide[] {
  const slides = body ? articleSlides(body) : [];
  const seen = new Set(slides.map((s) => s.src));
  for (const s of pictureSlides([entry])) {
    if (!seen.has(s.src)) {
      seen.add(s.src);
      slides.push(s);
    }
  }
  return slides;
}

/** The image gallery (`i`): the lightbox over the entry's pictures, or a note. */
export function openGallery(body: HTMLElement | undefined, entry: EntrySummary): void {
  const slides = entrySlides(body, entry);
  if (slides.length === 0) toast({ title: t("reader.no_images") });
  else openLightbox(slides, 0);
}
