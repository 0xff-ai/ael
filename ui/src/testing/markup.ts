/** The values of `attribute` in static markup, in document order. */
export const attributeValues = (html: string, attribute: string): string[] =>
  [...html.matchAll(new RegExp(` ${attribute}="([^"]*)"`, 'g'))].map((m) => m[1] ?? '');

/** Static markup with its tags removed. Entities stay escaped. */
export const textOf = (html: string): string => html.replaceAll(/<[^>]+>/g, '');
