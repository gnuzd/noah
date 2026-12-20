/** Shared layout strings so every screen lines up with the same rhythm. */
export const PAGE = "flex h-full flex-col";
export const PAGE_HEAD = "border-b px-6 py-4";
export const BODY = "min-h-0 flex-1 overflow-y-auto p-4";
export const WIDTH = "mx-auto flex w-full max-w-[1100px] flex-col gap-3";
export const CARD = "rounded-box border bg-base-100";
export const CARD_HEAD = "flex items-center justify-between gap-2 border-b px-4 py-2.5";
export const CARD_BODY = "p-4";
export const LABEL =
  "flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-[0.04em] text-muted";
export const TH =
  "h-8 px-4 text-left text-[11px] font-medium uppercase tracking-[0.04em] text-muted";
export const TD = "h-10 px-4 align-middle whitespace-nowrap";
/** For the one or two columns that can hold an arbitrary string: stays on a
 * single line, clips with an ellipsis, and the `title` gives the full text on
 * hover. `truncate` alone does nothing in a table cell — it needs the cap. */
export const CLIP = "max-w-[220px] truncate";
export const HINT = "text-[11px] text-muted";
