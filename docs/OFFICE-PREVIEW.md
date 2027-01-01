# DOCX main-part text preview (bounded Linux candidate)

This is a read-only text extraction from the conventional `word/document.xml`
part of an explicitly selected local DOCX file. It is not a Word renderer,
document editor, converter, import/export engine, or general Office parser.

- Linux only: the existing descriptor-pinned, no-link, local filesystem
  snapshot path copies at most 4 MiB of the selected file. No archive siblings,
  browser profiles, network, extraction to disk, or application launch.
- Only a single fixed unencrypted ZIP Store/Deflate member is read from the
  immutable memory snapshot. Its expanded size must be at most 1 MiB;
  the same native ZIP decoder checks actual output size and CRC, including
  forged central-directory size declarations. Its local header name and
  method must match the selected main part.
- The already locked quick-xml 0.42.0 UTF-8 event parser rejects DTDs, custom
  entities, processing instructions, malformed structures and non-UTF-8
  main parts. Bounds: 100,000 XML events, 64 levels, 128 attributes per tag
  and 512 KiB extracted text. Predefined XML entities and legal numeric
  character references are decoded; no other entities are expanded.
- Main-body paragraph/run text, tabs and line breaks only. No relationships
  are followed, no macros executed, no formulas evaluated, no embedded
  objects read. Headers, footers, comments, images, drawing text, styles,
  layout, advanced fields and alternate content are omitted. Hidden text
  may still appear; this is not a visual fidelity or complete-content guarantee.
- Unsupported or malformed documents fail closed with an error. Encrypted
  Office packages, XLSX, PPTX, legacy/macro-enabled Office files and non-Linux
  native platforms are not part of this candidate. Archive-contained/SAF
  Office previews are not added. The existing text search runs locally.
- Sources: [Microsoft WordprocessingML main part structure](https://learn.microsoft.com/en-us/office/open-xml/word/structure-of-a-wordprocessingml-document),
  [quick-xml 0.42 API](https://docs.rs/quick-xml/0.42.0/quick_xml/).
  MIT license in docs/licenses/quick-xml.txt; no new lock package/version.
