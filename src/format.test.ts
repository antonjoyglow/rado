import { describe, expect, it } from "vitest";
import type { Member, ReviewItem } from "./api";
import { age, ageColumn, ago, datesTooltip, draftMarker, HEAT_CAP, hideButton, LIST_WIDTH_PERCENT, prLabel, heat, newestFirst, nextReview, parseWhole, parseMinutes, parseScale, rowFacts, stepScale, TEXT_CHOICES, TEXT_SCALE, TEXT_STEP } from "./format";

const item = (over: Partial<ReviewItem>): ReviewItem => ({
  key: "pr:1", id: 1, provider: "ado", number: 1, title: "t", repo: "r", branch: "feature/x", members: [], newestAgeHours: 1, ticket: null, author: "a", target: "dev", releaseTarget: false, ageHours: 1,
  createdAt: "2026-11-04T11:00:00Z", updatedAt: null,
  required: false, viaGroup: false, draft: false, state: "needsReview", score: 50, tier: "normal", hidden: false, approvals: 0, objections: 0, comments: null,
  mention: null,
  actionable: over.state === undefined || over.state === "needsReview" || over.state === "reReview",
  ...over,
});

describe("nextReview", () => {
  const rows = [
    item({ key: "mine", state: "mine", actionable: true }),
    // Rust never marks a hidden row actionable.
    item({ key: "hidden", hidden: true, actionable: false }),
    item({ key: "stale", state: "stale" }),
    item({ key: "first" }),
    item({ key: "second", state: "reReview" }),
    item({ key: "approved", state: "approved" }),
  ];

  it("nothingOpened_isTheTopRankedReview", () => {
    expect(nextReview(rows, new Map())?.key).toBe("first");
  });

  it("topOneOpened_movesToTheNextReview", () => {
    expect(nextReview(rows, new Map([["first", 1000]]))?.key).toBe("second");
  });

  it("allOpened_isTheOneOpenedLongestAgo", () => {
    expect(nextReview(rows, new Map([["first", 2000], ["second", 1000]]))?.key).toBe("second");
  });

  it("noReviewWaiting_isNull", () => {
    expect(nextReview(rows.filter((r) => !["first", "second"].includes(r.key)), new Map())).toBeNull();
  });

  it("rowsWaitingOnlyForAReplyToAMention_areNeverNext", () => {
    const mention = { by: "ann", at: "2026-11-04T10:00:00Z" };
    const replies = [item({ key: "asked", state: "approved", mention, actionable: true }), item({ key: "pinged", state: "mentioned", mention, actionable: true })];
    expect(nextReview(replies, new Map())).toBeNull();
  });
});

describe("newestFirst", () => {
  it("rowsWithANewerPr_comeFirstEvenIfTheirOldestPrIsOlder", () => {
    const rows = [
      item({ key: "old", ageHours: 300, newestAgeHours: 300 }),
      item({ key: "aggregate", ageHours: 900, newestAgeHours: 2 }),
      item({ key: "week", ageHours: 170, newestAgeHours: 170 }),
    ];
    expect(newestFirst(rows).map((r) => r.key)).toEqual(["aggregate", "week", "old"]);
  });
});

describe("age", () => {
  it.each([[0, "new"], [5, "5h"], [23, "23h"], [24, "1d"], [47, "1d"], [48, "2d"], [100, "4d"]])("%i hours -> %s", (h, text) => {
    expect(age(h)).toBe(text);
  });
});

describe("ago", () => {
  const now = new Date("2026-11-04T12:00:00Z");
  it.each([
    [null, "never"],
    ["2026-11-04T11:59:30Z", "just now"],
    ["2026-11-04T11:57:00Z", "3 min ago"],
    ["2026-11-04T09:00:00Z", "3 h ago"],
  ])("%s -> %s", (iso, text) => {
    expect(ago(iso, now)).toBe(text);
  });
});

describe("heat", () => {
  it.each([
    [0, "hsl(225, 100%, 58%)"],
    [5, "hsl(197, 100%, 58%)"],
    [20, "hsl(113, 100%, 58%)"],
    [39, "hsl(6, 100%, 58%)"],
    [HEAT_CAP, "hsl(0, 100%, 58%)"],
    [123, "hsl(0, 100%, 58%)"],
    [-1, "hsl(225, 100%, 58%)"],
  ])("%i -> %s", (count, colour) => expect(heat(count)).toBe(colour));
});

describe("parseScale", () => {
  it.each([["100", 100], [" 75 ", 75], ["110", 110], ["200", 200], ["74", null], ["201", null], ["87.5", null], ["", null]])(
    "%s -> %s",
    (text, value) => expect(parseScale(text)).toBe(value),
  );
});

describe("stepScale", () => {
  it.each([
    [100, 1, 125], [100, -1, 75], [110, 1, 125], [110, -1, 100], [200, 1, 200], [75, -1, 75], [190, 1, 200], [80, -1, 75],
  ] as const)("%i step %i -> %i", (current, direction, next) => expect(stepScale(current, direction)).toBe(next));
});

describe("text size", () => {
  it.each([["100", 100], [" 80 ", 80], ["117", 117], ["150", 150], ["79", null], ["151", null], ["99.5", null], ["", null]])(
    "parse %s -> %s",
    (text, value) => expect(parseWhole(text, TEXT_SCALE)).toBe(value),
  );
  it.each([
    [100, 1, 105], [100, -1, 95], [117, 1, 120], [117, -1, 115], [150, 1, 150], [80, -1, 80], [148, 1, 150], [82, -1, 80],
  ] as const)("%i step %i -> %i", (current, direction, next) => expect(stepScale(current, direction, TEXT_STEP, TEXT_SCALE)).toBe(next));
  it("everyChip_isReachedByTheButtons", () => {
    for (const chip of TEXT_CHOICES) expect(stepScale(stepScale(chip, -1, TEXT_STEP, TEXT_SCALE), 1, TEXT_STEP, TEXT_SCALE)).toBe(chip);
  });
});

describe("ageColumn", () => {
  const now = new Date("2026-11-04T12:00:00Z");
  it("withActivity_labelsOpenedAndActive", () =>
    expect(ageColumn("2026-10-30T12:00:00Z", "2026-11-04T10:00:00Z", now)).toEqual({ opened: "opened 5d ago", active: "active 2h ago" }));
  it("noActivity_showsOnlyOpened", () => expect(ageColumn("2026-11-04T09:00:00Z", null, now)).toEqual({ opened: "opened 3h ago", active: null }));
  it("withinTheHour_isJustNow", () =>
    expect(ageColumn("2026-11-04T11:40:00Z", "2026-11-04T11:50:00Z", now)).toEqual({ opened: "opened just now", active: "active just now" }));
  it("bothPartsUseTheSameClock_soActivityIsNeverOlderThanOpening", () => {
    const later = new Date("2026-11-04T15:00:00Z");
    expect(ageColumn("2026-11-04T09:00:00Z", "2026-11-04T09:30:00Z", later)).toEqual({ opened: "opened 6h ago", active: "active 5h ago" });
  });
});

describe("parseWhole", () => {
  it("acceptsWholeNumbersInRange", () => expect(parseWhole(" 33 ", LIST_WIDTH_PERCENT)).toBe(33));
  it("rejectsOutOfRangeFractionsAndText", () => {
    for (const text of ["19", "101", "33.5", "", "wide"]) expect(parseWhole(text, LIST_WIDTH_PERCENT), text).toBeNull();
  });
  it("rejectsBlank_evenWhenZeroIsInRange", () => {
    for (const text of ["", "  "]) expect(parseWhole(text, [0, 100]), JSON.stringify(text)).toBeNull();
  });
});

const member = (over: Partial<Member>): Member => ({
  id: 1, provider: "ado", number: 1, repo: "WebApp", title: "t", url: "u", state: "mine", createdAt: "C", updatedAt: "U", agentDraft: null, ...over,
});

describe("draftMarker", () => {
  it("isNull_withoutADraft", () => expect(draftMarker(member({}))).toBeNull());

  it("linked_namesWhereTheDraftOpens", () =>
    expect(draftMarker(member({ agentDraft: { host: "github.com" } }))).toEqual({ title: "Open the agent's draft review of WebApp !1 (github.com)", linked: true }));

  it("withoutALink_saysRadoHasNone", () =>
    expect(draftMarker(member({ agentDraft: { host: null } }))).toEqual({
      title: "An agent drafted a review of WebApp !1 at its latest commit; Rado has no link to it",
      linked: false,
    }));
});

describe("rowFacts", () => {
  it("singlePr_isJustTheAuthor", () => expect(rowFacts(item({ members: [member({})] }))).toEqual([{ text: "a" }]));

  it("pendingMention_namesWhoAfterTheAuthor", () =>
    expect(rowFacts(item({ mention: { by: "ann", at: "2026-11-04T10:00:00Z" } }))).toEqual([
      { text: "a" },
      { text: "@ ann", kind: "tag", title: "ann mentioned you; you haven't commented since" },
    ]));

  it("aggregate_splitsCountBranchAndAuthorIntoSeparatePhrases", () =>
    expect(rowFacts(item({ members: [member({}), member({ id: 2 })] }))).toEqual([
      { text: "2 PRs", kind: "tag" },
      { text: "feature/x", kind: "branch" },
      { text: "a" },
    ]));

  it("everyFact_inDisplayOrderWithItsKindAndTooltip", () =>
    expect(rowFacts(item({
      required: true, approvals: 2, objections: 1, comments: { total: 3, openThreads: 1 }, draft: true, releaseTarget: true, target: "main",
    }))).toEqual([
      { text: "a" },
      { text: "required", kind: "required" },
      { text: "✓ 2", kind: "approved", title: "2 approved" },
      { text: "✗ 1", kind: "objected", title: "1 rejected or waiting for author" },
      { text: "3 comments", kind: "comments" },
      { text: "1 open", kind: "tag", title: "1 open thread" },
      { text: "draft", kind: "tag" },
      { text: "→ main", kind: "tag", title: "Merges into main" },
    ]));

  it("oneComment_isSingularAndNoOpenThreadsAreLeftOut", () =>
    expect(rowFacts(item({ comments: { total: 1, openThreads: 0 } })).slice(1)).toEqual([{ text: "1 comment", kind: "comments" }]));

  it("noComments_isLeftOut", () =>
    expect(rowFacts(item({ comments: { total: 0, openThreads: 0 } }))).toEqual([{ text: "a" }]));
});

describe("datesTooltip", () => {
  it("listsEachPrWithItsTimes_relatedOrQuietPrsShowOnlyOpened", () =>
    expect(datesTooltip([member({}), member({ id: 2, number: 2, repo: "Core", state: null, updatedAt: null })], (iso) => `<${iso}>`)).toBe(
      "WebApp !1: opened <C> · last activity <U>\nCore !2: opened <C>",
    ));
});

describe("prLabel", () => {
  it.each([
    [{ repo: "WebApp", provider: "ado", number: 3353 }, "WebApp !3353"],
    [{ repo: "rado", provider: "github", number: 4 }, "rado #4"],
  ] as const)("%o -> %s", (pr, label) => expect(prLabel(pr)).toBe(label));
});

describe("parseMinutes", () => {
  it.each([["3", 3], [" 15 ", 15], ["120", 120], ["0", null], ["121", null], ["2.5", null], ["", null], ["abc", null]])(
    "%s -> %s",
    (text, value) => expect(parseMinutes(text)).toBe(value),
  );
});

describe("hideButton", () => {
  it("rowOfOthersPrs_isNotMine", () =>
    expect(hideButton(item({ members: [member({ state: "needsReview" })] })).label).toBe("Not mine"));
  it("reviewLeadingABranchWithMyPr_isHide", () =>
    expect(hideButton(item({ state: "needsReview", members: [member({ id: 2, state: "needsReview" }), member({ id: 1, state: "mine" })] })).label).toBe("Hide"));
  it("hiddenRow_isShow", () => expect(hideButton(item({ hidden: true, actionable: false })).label).toBe("Show"));
});
