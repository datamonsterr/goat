import { expect, it } from "vitest";
import { countThreadSearchOccurrences, findThreadSearchOccurrences } from "./threadSearch.ts";

it("finds non-overlapping occurrences without invalidating Unicode offsets", () => {
  expect(findThreadSearchOccurrences("Deploy the Deployment", "deploy")).toEqual([0, 11]);
  expect(findThreadSearchOccurrences("aaaa", "aa")).toEqual([0, 2]);
  expect(findThreadSearchOccurrences("İİİ needle", "needle")).toEqual([4]);
});

it("matches both Greek sigma forms without changing source offsets", () => {
  expect(findThreadSearchOccurrences("ΟΣ ος οσ", "Σ")).toEqual([1, 4, 7]);
  expect(findThreadSearchOccurrences("ΟΣ ος οσ", "ς")).toEqual([1, 4, 7]);
  expect(findThreadSearchOccurrences("İ ΟΣ", "Σ")).toEqual([3]);
});

it("matches straight and curly apostrophes without changing source offsets", () => {
  expect(findThreadSearchOccurrences("don't don’t", "don’t")).toEqual([0, 6]);
  expect(findThreadSearchOccurrences("İ don‘t", "don't")).toEqual([2]);
});

it("matches dotted capital I without changing source offsets", () => {
  expect(findThreadSearchOccurrences("📍 İstanbul ıstanbul i\u0307stanbul", "istanbul")).toEqual([
    3,
  ]);
  expect(findThreadSearchOccurrences("Istanbul istanbul", "İSTANBUL")).toEqual([0, 9]);
});

it("normalizes Unicode to NFC when counting without shifting raw UTF-16 highlight offsets", () => {
  const nfdHangul = "한글".normalize("NFD");
  expect(countThreadSearchOccurrences(nfdHangul, "한글")).toBe(1);
  expect(countThreadSearchOccurrences("한글", nfdHangul)).toBe(1);
  expect(countThreadSearchOccurrences("cafe\u0301 CAFÉ", "café")).toBe(2);

  // Highlight offsets apply directly to the original DOM string, so NFD prefixes must not shift later offsets.
  const nfdPrefix = `${nfdHangul} needle`;
  const nfdOffsets = findThreadSearchOccurrences(nfdPrefix, "needle");
  expect(nfdOffsets).toEqual([nfdPrefix.indexOf("needle")]);
  expect(nfdPrefix.slice(nfdOffsets[0]!, nfdOffsets[0]! + "needle".length)).toBe("needle");

  const nfdLatin = "cafe\u0301 needle";
  const latinOffsets = findThreadSearchOccurrences(nfdLatin, "needle");
  expect(latinOffsets).toEqual([nfdLatin.indexOf("needle")]);
  expect(nfdLatin.slice(latinOffsets[0]!, latinOffsets[0]! + "needle".length)).toBe("needle");
});

it("keeps counts accurate across large text, unmatched surrogates, and folding edges", () => {
  expect(countThreadSearchOccurrences("", "İ")).toBe(0);
  expect(countThreadSearchOccurrences("İ😀\ud800".repeat(25_000), "i😀\ud800")).toBe(25_000);
  for (const [text, query, expected] of [
    ["", "a", 0],
    ["abc", "", 0],
    ["", "", 0],
    ["ab", "abc", 0],
    ["aaa", "aaa", 1],
    ["aaaaa", "aa", 2],
    ["ABC abc AbC", "aBc", 3],
    ["straße STRASSE", "straße", 1],
    ["ﬁle file", "file", 1],
    ["🙂🙂🙂", "🙂", 3],
    ["‘quoted’", "'quoted'", 1],
    ["'quoted'", "‘quoted’", 1],
    ["ıi", "I", 1],
  ] as const) {
    expect(countThreadSearchOccurrences(text, query), JSON.stringify([text, query])).toBe(expected);
  }
});
