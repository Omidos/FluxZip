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

## XLSX conventional cell preview (Linux only)

- One descriptor-pinned selected local file, at most 4 MiB compressed; reads only the exact conventional part `xl/worksheets/sheet1.xml`, and `xl/sharedStrings.xml` only if a cell references it. This physical part is not necessarily the workbook's first visible sheet. Other workbook layouts are unsupported; no relationship resolution.
- Each expanded XML part at most 1 MiB, at most 100,000 pull events and 64 nesting levels; 4,096 explicit unique A1 references, 8,192 shared strings, 16 KiB per value and 512 KiB final preview. Oversize or malformed input is rejected rather than shown as complete. Exact textual numeric lexemes are preserved, not converted through floating point.
- Recognizes shared strings, inline/rich text, boolean, ordinary/cached string/number/date/error values. Text displayed with quotes and escapes for clarity, including formula-like literal text. Raw OOXML string escapes, numeric/date serials and styles are not interpreted. Formula definitions are ignored; only saved cached values are shown (marked as such), and no formula or external link is evaluated.
- No workbook/worksheet relations, external or network resources, macros, charts, images, style/date formatting, worksheets other than the fixed part, editing, import, Office process, browser profiles, or extraction to disk. Hidden cells may appear.
- References: [Working with sheets](https://learn.microsoft.com/office/open-xml/spreadsheet/working-with-sheets), [Working with shared strings](https://learn.microsoft.com/en-us/office/open-xml/spreadsheet/working-with-the-shared-string-table), [Working with formulas](https://learn.microsoft.com/office/open-xml/spreadsheet/working-with-formulas). Uses the existing pinned quick-xml and ZIP implementation; no new dependencies.

## PPTX conventional slide text (Linux only)

- Direct selected local file, at most 4 MiB compressed; reads only the exact physical `ppt/slides/slide1.xml` XML part, which may not be the first visible slide in the presentation. No presentation or slide relationship resolution.
- Same bounded ZIP integrity/decompression and shared UTF-8 XML walker as DOCX/XLSX: ≤1 MiB expanded XML, 100,000 pull events, 64 levels, 512 KiB final text. Rejects malformed/oversize input, DTD/custom entities/processing instructions.
- Conventional shape text, nested group shapes, and table cell text are shown in XML source order. Paragraphs and explicit text breaks are retained. Fields, alternative content, hidden/layout state, styling, notes, images, charts, media, animations, embedded objects, links and other slide parts are not rendered/fetched; hidden text may appear.
- No editing, Office process, macros, relationship traversal, scripts, external resources, network, extraction or presentation rendering/casting. PPTM and other unsupported formats remain unavailable.
- References: [PresentationML structure](https://learn.microsoft.com/office/open-xml/presentation/structure-of-a-presentationml-document), [Get all text in a slide](https://learn.microsoft.com/en-us/office/open-xml/presentation/how-to-get-all-the-text-in-a-slide-in-a-presentation), [Shape text body](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.presentation.textbody). No new dependencies.
