/// <reference types="vite/client" />
import { describe, expect, it } from 'vitest';

// design §10: no HTML string sinks anywhere in frontend/src (tests included). ESLint's no-restricted-properties
// enforces it too; this test also catches computed or string-built access the lint rule cannot see. The names are
// assembled here so this file does not match itself.
const SINKS = ['inner', 'outer', 'insertAdjacent'].map((prefix) => `${prefix}HTML`);

const SOURCES = import.meta.glob<string>('./**/*.ts', { query: '?raw', import: 'default', eager: true });

describe('frontend sources', () => {
  it('are found', () => {
    expect(Object.keys(SOURCES)).toContain('./contact/render.ts');
  });

  it('never use HTML string sinks', () => {
    const hits = Object.entries(SOURCES).flatMap(([path, source]) =>
      SINKS.filter((sink) => source.includes(sink)).map((sink) => `${path}: ${sink}`),
    );
    expect(hits).toEqual([]);
  });
});
