import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { SearchSnippet } from "@/components/search-snippet";

describe("SearchSnippet", () => {
  it("marks the matched words and keeps the rest as text", () => {
    const { container } = render(<SearchSnippet text={"the flux capacitor was wired\nbackwards"} />);
    expect([...container.querySelectorAll("mark")].map((m) => m.textContent)).toEqual(["flux", "wired"]);
    expect(container.textContent).toBe("the flux capacitor was wired backwards");
  });
  it("never renders markup from the text", () => {
    const { container } = render(<SearchSnippet text={"<img src=x onerror=alert(1)> hit"} />);
    expect(container.querySelector("img")).toBeNull();
    expect(container.textContent).toContain("<img src=x onerror=alert(1)>");
  });
});
