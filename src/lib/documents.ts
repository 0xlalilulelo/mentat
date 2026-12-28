// The file types Mentat treats as a book or document. One list drives three
// things, kept in step by documents.test.ts: the "attach a file" picker, the
// Rust check when a path is saved (util.rs DOCUMENT_EXTS), and the files the
// app may ask the operating system to open (capabilities/default.json).
export const DOCUMENT_EXTENSIONS: readonly string[] = [
  "pdf",
  "epub",
  "mobi",
  "azw3",
  "djvu",
  "txt",
  "md",
];

/** "pdf" → "[pP][dD][fF]": the capability globs are case-sensitive, file names are not. */
function anyCase(ext: string): string {
  return [...ext]
    .map((c) => (c.toLowerCase() === c.toUpperCase() ? c : `[${c.toLowerCase()}${c.toUpperCase()}]`))
    .join("");
}

/** The path patterns `opener:allow-open-path` must list: documents, anywhere on disk. */
export function openPathPatterns(): string[] {
  return DOCUMENT_EXTENSIONS.map((ext) => `**/*.${anyCase(ext)}`);
}
