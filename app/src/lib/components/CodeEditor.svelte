<script lang="ts">
  import { yaml } from "@codemirror/lang-yaml";
  import { HighlightStyle, StreamLanguage, syntaxHighlighting } from "@codemirror/language";
  import { Compartment } from "@codemirror/state";
  import { EditorView, basicSetup } from "codemirror";
  import { tags } from "@lezer/highlight";
  import { onMount } from "svelte";
  import { cn } from "$lib/utils/cn";

  let {
    value = $bindable(""),
    language = "yaml",
    readOnly = false,
    class: cls = "",
  }: {
    value?: string;
    /** `yaml` for compose files, `env` for dotenv, `text` for none. */
    language?: "yaml" | "env" | "text";
    readOnly?: boolean;
    class?: string;
  } = $props();

  /* Tokens live on `:root`; `--color-muted` is `@theme inline` and never emitted. */
  const MUTED = "color-mix(in oklab, var(--base-content) 62%, transparent)";
  const MUTED_2 = "color-mix(in oklab, var(--base-content) 42%, transparent)";
  const SELECTION = "color-mix(in oklab, var(--primary) 28%, transparent)";

  const theme = EditorView.theme(
    {
      "&": { color: "var(--base-content)", backgroundColor: "transparent", height: "100%" },
      ".cm-scroller": { fontFamily: "var(--font-mono)", fontSize: "12px", lineHeight: "1.65" },
      ".cm-content": { padding: "10px 0", caretColor: "var(--base-content)" },
      ".cm-gutters": { backgroundColor: "transparent", color: MUTED_2, border: "none" },
      ".cm-activeLine": { backgroundColor: "color-mix(in oklab, var(--base-content) 4%, transparent)" },
      ".cm-activeLineGutter": { backgroundColor: "transparent", color: MUTED },
      ".cm-selectionBackground, .cm-content ::selection": { backgroundColor: SELECTION },
      "&.cm-focused .cm-selectionBackground": { backgroundColor: SELECTION },
      ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--base-content)" },
      ".cm-panels": { backgroundColor: "var(--base-200)", color: "var(--base-content)" },
      ".cm-tooltip": { backgroundColor: "var(--base-100)", border: "1px solid var(--base-300)" },
    },
    { dark: window.matchMedia("(prefers-color-scheme: dark)").matches },
  );

  const highlight = HighlightStyle.define([
    { tag: [tags.keyword, tags.operatorKeyword], color: "var(--info)" },
    { tag: [tags.function(tags.variableName), tags.labelName], color: "var(--primary)" },
    { tag: [tags.typeName, tags.className, tags.namespace], color: "var(--warning)" },
    { tag: [tags.number, tags.bool, tags.null, tags.atom], color: "var(--warning)" },
    { tag: [tags.string, tags.special(tags.string)], color: "var(--success)" },
    { tag: [tags.comment, tags.lineComment], color: MUTED_2, fontStyle: "italic" },
    { tag: [tags.punctuation, tags.bracket, tags.separator, tags.operator], color: MUTED },
    { tag: [tags.propertyName, tags.definition(tags.propertyName)], color: "var(--primary)" },
    { tag: tags.invalid, color: "var(--error)" },
  ]);

  /** dotenv: `KEY=value` lines, `#` comments, `export` prefix, quoted values. */
  const dotenv = StreamLanguage.define({
    name: "dotenv",
    token(stream) {
      if (stream.sol()) {
        stream.eatSpace();
        if (stream.eol()) return null;
        if (stream.peek() === "#") {
          stream.skipToEnd();
          return "comment";
        }
        if (stream.match(/export(?=\s)/)) return "keyword";
        if (stream.match(/[A-Za-z_][A-Za-z0-9_.]*/)) return "propertyName";
      }
      if (stream.eatSpace() || stream.eol()) return null;
      if (stream.peek() === "#") {
        stream.skipToEnd();
        return "comment";
      }
      if (stream.match(/[=:]/)) return "operator";
      if (stream.match(/"(?:[^"\\]|\\.)*"?/)) return "string";
      if (stream.match(/'(?:[^'\\]|\\.)*'?/)) return "string";
      if (stream.match(/\$\{[^}]*\}/)) return "string";
      stream.match(/\S+/);
      return "string";
    },
  });

  const mode = (lang: "yaml" | "env" | "text") =>
    lang === "yaml" ? yaml() : lang === "env" ? dotenv : [];

  let host: HTMLDivElement;
  let view: EditorView | undefined;
  const languageConf = new Compartment();
  const editableConf = new Compartment();

  onMount(() => {
    view = new EditorView({
      parent: host,
      doc: value,
      extensions: [
        basicSetup,
        languageConf.of(mode(language)),
        editableConf.of(EditorView.editable.of(!readOnly)),
        theme,
        syntaxHighlighting(highlight),
        EditorView.lineWrapping,
        EditorView.updateListener.of((update) => {
          if (update.docChanged) value = update.state.doc.toString();
        }),
      ],
    });
    return () => view?.destroy();
  });

  // A reload or a "reset" can replace the text while the editor is open.
  $effect(() => {
    const text = value;
    if (!view || text === view.state.doc.toString()) return;
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text } });
  });

  $effect(() => {
    if (!view) return;
    view.dispatch({
      effects: [
        languageConf.reconfigure(mode(language)),
        editableConf.reconfigure(EditorView.editable.of(!readOnly)),
      ],
    });
  });
</script>

<div
  bind:this={host}
  class={cn(
    "h-full min-h-0 overflow-hidden [&_.cm-editor]:h-full [&_.cm-editor.cm-focused]:outline-none [&_.cm-scroller]:overflow-auto",
    cls,
  )}
></div>
