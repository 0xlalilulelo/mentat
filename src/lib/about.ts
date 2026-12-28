// What Mentat is built from and bundles, with the notices those licences
// require. Shown in Settings → About. about.test.ts checks this list against
// package.json, Cargo.toml and the fonts main.tsx loads, so adding a
// dependency without crediting it fails the tests.

export interface Attribution {
  name: string;
  licence: string;
  url: string;
  /** Copyright or citation line the licence asks to be shown. */
  notice?: string;
  /** npm packages / Rust crates this entry covers (used by the tests). */
  packages?: string[];
}

export interface AttributionGroup {
  title: string;
  /** Plain-language note on what the licences in this group mean for the user. */
  note?: string;
  items: Attribution[];
}

const OFL = "SIL Open Font License 1.1";

export const ATTRIBUTION_GROUPS: AttributionGroup[] = [
  {
    title: "Koine Greek card packs",
    note:
      "The bundled Greek vocabulary, parsing and cloze packs are derived from the data below and " +
      "are themselves shared under CC BY-SA 3.0: you may copy and adapt them if you credit the " +
      "sources and share your version under the same licence.",
    items: [
      {
        name: "MorphGNT: SBLGNT Edition",
        licence: "CC BY-SA 3.0",
        url: "https://github.com/morphgnt/sblgnt",
        notice: "Tauber, J. K., ed. (2017) MorphGNT: SBLGNT Edition. Version 6.12. Morphological parsing and lemmatization.",
      },
      {
        name: "MorphGNT morphological-lexicon",
        licence: "CC BY-SA 3.0",
        url: "https://github.com/morphgnt/morphological-lexicon",
        notice: "Lexeme data; glosses derived from John Jeffrey Dodson's public-domain Greek lexicon.",
      },
      {
        name: "SBL Greek New Testament",
        licence: "CC BY 4.0",
        url: "https://github.com/Faithlife/SBLGNT",
        notice:
          "Greek text: The Greek New Testament: SBL Edition. Copyright 2010 by the Society of " +
          "Biblical Literature and Logos Bible Software.",
      },
    ],
  },
  {
    title: "Typefaces",
    items: [
      {
        name: "Inter",
        licence: OFL,
        url: "https://github.com/rsms/inter",
        notice: "Copyright The Inter Project Authors.",
        packages: ["@fontsource-variable/inter"],
      },
      {
        name: "JetBrains Mono",
        licence: OFL,
        url: "https://github.com/JetBrains/JetBrainsMono",
        notice: "Copyright The JetBrains Mono Project Authors.",
        packages: ["@fontsource-variable/jetbrains-mono"],
      },
      {
        name: "Newsreader",
        licence: OFL,
        url: "https://github.com/productiontype/Newsreader",
        notice: "Copyright The Newsreader Project Authors.",
        packages: ["@fontsource-variable/newsreader"],
      },
      {
        name: "Gentium Book Plus",
        licence: OFL,
        url: "https://software.sil.org/gentium/",
        notice: "Copyright SIL International. Used for Greek text.",
        packages: ["@fontsource/gentium-book-plus"],
      },
    ],
  },
  {
    title: "Software",
    items: [
      {
        name: "Tauri",
        licence: "MIT or Apache-2.0",
        url: "https://tauri.app",
        packages: [
          "tauri",
          "tauri-plugin-dialog",
          "tauri-plugin-opener",
          "tauri-plugin-single-instance",
          "@tauri-apps/api",
          "@tauri-apps/plugin-dialog",
          "@tauri-apps/plugin-opener",
        ],
      },
      {
        name: "React",
        licence: "MIT",
        url: "https://react.dev",
        packages: ["react", "react-dom"],
      },
      {
        name: "PDF.js",
        licence: "Apache-2.0",
        url: "https://github.com/mozilla/pdf.js",
        notice:
          "Copyright Mozilla Foundation. Its bundled decoders and fonts (OpenJPEG, JBIG2, qcms, " +
          "Liberation fonts) ship with their own licence files.",
        packages: ["pdfjs-dist"],
      },
      {
        name: "Epub.js",
        licence: "BSD-2-Clause",
        url: "https://github.com/futurepress/epub.js",
        packages: ["epubjs"],
      },
      {
        name: "FSRS scheduler (rs-fsrs)",
        licence: "MIT",
        url: "https://github.com/open-spaced-repetition/rs-fsrs",
        notice: "Copyright Open Spaced Repetition. Decides when each card comes back.",
        packages: ["rs-fsrs"],
      },
      {
        name: "SQLite and rusqlite",
        licence: "Public domain (SQLite) · MIT (rusqlite)",
        url: "https://www.sqlite.org",
        notice: "Stores the vault.",
        packages: ["rusqlite"],
      },
      {
        name: "Rust libraries",
        licence: "MIT or Apache-2.0",
        url: "https://crates.io",
        notice: "serde, serde_json, chrono, thiserror, walkdir, calamine, rfd.",
        packages: ["serde", "serde_json", "chrono", "thiserror", "walkdir", "calamine", "rfd"],
      },
    ],
  },
];

export function allAttributions(): Attribution[] {
  return ATTRIBUTION_GROUPS.flatMap((group) => group.items);
}
