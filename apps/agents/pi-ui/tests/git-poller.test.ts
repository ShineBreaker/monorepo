import { describe, expect, test } from "bun:test";
import { parsePorcelainV2 } from "../data/git-poller.ts";

describe("data/git-poller", () => {
  test("parses branch, ahead/behind, staged, modified, and untracked entries", () => {
    const sample = [
      "# branch.oid a1b2c3d4e5f67890",
      "# branch.head feat/eva-hud",
      "# branch.upstream origin/feat/eva-hud",
      "# branch.ab +2 -1",
      "1 M. N... 100644 100644 100644 111 222 src/a.ts",
      "1 .M N... 100644 100644 100644 111 222 src/b.ts",
      "1 MM N... 100644 100644 100644 111 222 src/c.ts",
      "? untracked.txt",
    ].join("\n");

    const parsed = parsePorcelainV2(sample);
    expect(parsed).toEqual({
      branch: "feat/eva-hud",
      dirty: 4,
      staged: 2,
      ahead: 2,
      behind: 1,
    });
  });

  test("handles detached HEAD and clean initial branch", () => {
    const detached = [
      "# branch.oid deadbeef123456",
      "# branch.head (detached)",
      "u UU N... 100644 100644 100644 100644 1 2 3 conflict.ts",
    ].join("\n");

    expect(parsePorcelainV2(detached)).toEqual({
      branch: "@deadbee",
      dirty: 1,
      staged: 0,
      ahead: 0,
      behind: 0,
    });
  });
});
