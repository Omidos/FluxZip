/** Text payloads with these explicit extensions are formatted as Markdown. */
export function isMarkdownFile(name: string): boolean {
  return /\.(?:md|markdown|mdown|mkd|mkdn)$/i.test(name);
}
