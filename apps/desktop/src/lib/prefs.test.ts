import { describe, expect, it } from "vitest";
import { setActiveMachine } from "./machine";
import { getPrefs, noteInstalledApps, setPrefs } from "./prefs";

describe("prefs", () => {
  it("swaps a local-only editor for one that reaches the machine", () => {
    noteInstalledApps(["goland", "zed", "terminal"]);
    setPrefs({ editor: "goland" });
    expect(getPrefs().editor).toBe("goland");
    setActiveMachine("lab");
    expect(getPrefs().editor).toBe("zed");
    setActiveMachine(null);
    expect(getPrefs().editor).toBe("goland");
  });
});
