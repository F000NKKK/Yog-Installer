import { expect, it } from "vitest";
import { catalogText } from "./catalogText";

it("uses the owner's exact locale without overriding application translations", () => {
  const entry = { name: "Install", description: "External kit", localized: {
    ru: { name: "Набор разработки", description: "Внешний комплект" },
    "zh-CN": { name: "开发套件" },
  }};
  expect(catalogText(entry, "name", "ru")).toBe("Набор разработки");
  expect(catalogText(entry, "description", "zh-CN")).toBe("External kit");
  expect(catalogText(entry, "name", "en")).toBe("Install");
  expect(catalogText({ name: "Old catalog" }, "name", "ru")).toBe("Old catalog");
});
