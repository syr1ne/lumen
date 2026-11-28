import { QueryClient, QueryClientProvider } from "@tanstack/solid-query";
import { render } from "solid-js/web";
import { describe, expect, it, vi } from "vitest";
import type { Condition } from "../../api/client";
import { ConditionEditor } from "./ConditionEditor";
import { blankCondition, cleanConditions, rowProblem, withField } from "./conditions";

describe("a number condition", () => {
  it("keeps what was typed, so a bad number is flagged instead of the row being dropped", () => {
    const host = document.createElement("div");
    document.body.append(host); // input events are delegated to the document
    const onChange = vi.fn<(groups: Condition[][]) => void>();
    const groups = [[withField(blankCondition(), "media_count")]];
    const dispose = render(
      () => (
        <QueryClientProvider client={new QueryClient()}>
          <ConditionEditor groups={groups} onChange={onChange} />
        </QueryClientProvider>
      ),
      host,
    );
    const input = host.querySelector<HTMLInputElement>("input.condition-value");
    if (!input) throw new Error("no value field");
    input.value = "10s";
    input.dispatchEvent(new InputEvent("input", { bubbles: true }));
    const typed = onChange.mock.calls.at(-1)?.[0][0]?.[0];
    expect(typed?.value).toBe("10s");
    if (!typed) throw new Error("no change");
    expect(rowProblem(typed)).toBe("rules.problem.number");
    expect(cleanConditions([[typed]]).any).toHaveLength(1);
    dispose();
    host.remove();
  });
});
