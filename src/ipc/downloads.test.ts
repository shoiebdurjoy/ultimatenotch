import { describe, expect, it } from "vitest";
import { bytes, eta, folderOf } from "./downloads";

describe("downloads helpers", () => {
  it("takes the folder of a Windows or POSIX path", () => {
    expect(folderOf("D:\\Downloads\\Compressed\\Shorts Editors Package.rar")).toBe("D:\\Downloads\\Compressed");
    expect(folderOf("/home/u/Downloads/a.zip")).toBe("/home/u/Downloads");
  });

  it("formats sizes of huge files", () => {
    expect(bytes(7.9 * 1024 ** 3)).toBe("7.9 GB");
    expect(bytes(120 * 1024 ** 4)).toBe("120 TB");
  });

  it("gives hours for long downloads", () => {
    expect(eta(100 * 1024 ** 3, 10 * 1024 ** 2)).toMatch(/^2 h/);
  });
});
