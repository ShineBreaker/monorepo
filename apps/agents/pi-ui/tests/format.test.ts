import { describe, expect, test } from "bun:test";
import { visibleWidth } from "@earendil-works/pi-tui";
import {
  fitAngularBorder,
  fitExactWidth,
  fmtDuration,
  fmtTokens,
  makeFineBar,
  shortPath,
} from "../shared/format.ts";

describe("shared/format", () => {
  test("fmtDuration formats seconds, minutes, hours", () => {
    expect(fmtDuration(0)).toBe("0s");
    expect(fmtDuration(45_000)).toBe("45s");
    expect(fmtDuration(125_000)).toBe("2m5s");
    expect(fmtDuration(3_720_000)).toBe("1h2m");
  });

  test("fmtTokens formats compact units", () => {
    expect(fmtTokens(850)).toBe("850");
    expect(fmtTokens(1500)).toBe("1.5k");
    expect(fmtTokens(45_200)).toBe("45k");
    expect(fmtTokens(1_350_000)).toBe("1.4M");
  });

  test("shortPath compacts home and deep paths", () => {
    expect(shortPath("/home/user/projects/pi-ui", "/home/user")).toBe("~/projects/pi-ui");
    expect(shortPath("/home/user", "/home/user")).toBe("~");
    expect(shortPath("/var/log/nginx/error", "/home/user")).toBe("nginx/error");
  });

  test("makeFineBar preserves exact cell width", () => {
    expect(visibleWidth(makeFineBar(0, 8))).toBe(8);
    expect(visibleWidth(makeFineBar(42, 8))).toBe(8);
    expect(visibleWidth(makeFineBar(100, 8))).toBe(8);
  });

  test("fitAngularBorder stays strictly within width across all widths", () => {
    const color = (s: string) => `\x1b[38;2;255;149;0m${s}\x1b[0m`;
    const left = ` \x1b[1mUNIT-01\x1b[0m // very-long-project-name/subpath `;
    const right = ` \x1b[32mmain ●12 ↑3 ↓1\x1b[0m · 02:22 `;

    for (const width of [0, 1, 2, 3, 5, 10, 20, 40, 80, 120]) {
      const line = fitAngularBorder(left, right, width, color, "┏", "┓");
      if (width === 0) {
        expect(line).toBe("");
      } else {
        expect(visibleWidth(line)).toBe(width);
      }
    }
  });

  test("fitExactWidth pads and truncates to exact width", () => {
    expect(visibleWidth(fitExactWidth("abc", 10))).toBe(10);
    expect(visibleWidth(fitExactWidth("abcdefghijkl", 5))).toBe(5);
    expect(fitExactWidth("abc", 0)).toBe("");
  });
});
