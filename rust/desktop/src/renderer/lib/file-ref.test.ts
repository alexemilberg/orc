import { describe, expect, it } from "vitest";
import { codeFileRef, linkFileRef } from "./file-ref";

describe("linkFileRef", () => {
	it.each([
		["src/a.ts", "src/a.ts", undefined],
		["./README.md", "./README.md", undefined],
		["Makefile", "Makefile", undefined],
		["a.ts:12", "a.ts", 12],
		["src/a.ts:12:5", "src/a.ts", 12],
		["src/a.ts:12-20", "src/a.ts", 12],
		["src/a.ts#L12", "src/a.ts", 12],
		["src/a.ts#L12-L20", "src/a.ts", 12],
		["Makefile#L12", "Makefile", 12],
		["Dockerfile:3", "Dockerfile", 3],
		["LICENSE:3", "LICENSE", 3],
		["docs/a.md#setup", "docs/a.md", undefined],
		["my%20notes/a.md", "my notes/a.md", undefined],
		["/home/me/a.ts:3", "/home/me/a.ts", 3],
		["C:/w/a.ts:3", "C:/w/a.ts", 3],
		["C:%5Cw%5Ca.ts", "C:\\w\\a.ts", undefined],
		["/C:/w/a.ts", "C:/w/a.ts", undefined],
		["file:///C:/w/a.ts#L4", "C:/w/a.ts", 4],
		["file:///home/a.ts", "/home/a.ts", undefined],
	])("%s", (href, path, line) => expect(linkFileRef(href)).toEqual({ path, line }));

	it.each([undefined, "", "#top", "https://x.dev/a.ts", "https://x.dev/a.ts:12", "//host/a.ts", "\\\\host\\a.ts", "%5C%5Chost/a.ts", "file://host/a.ts", "mailto:a@b.c", "javascript:alert(1)", "tel:123", "localhost:3000"])(
		"leaves %s alone",
		(href) => expect(linkFileRef(href)).toBeNull(),
	);
});

describe("codeFileRef", () => {
	it("takes a path with a folder and an extension", () => {
		expect(codeFileRef("src/a.ts:12")).toEqual({ path: "src/a.ts", line: 12 });
		expect(codeFileRef("docker/Dockerfile")).toEqual({ path: "docker/Dockerfile" });
		expect(codeFileRef("App.Tests/Foo.cs")).toEqual({ path: "App.Tests/Foo.cs" });
		expect(codeFileRef("rust/Cargo.lock")).toEqual({ path: "rust/Cargo.lock" });
		expect(codeFileRef("C:\\w\\a.ts")).toEqual({ path: "C:\\w\\a.ts" });
	});
	it.each(["foo.bar", "~/.orc", "~/.claude/settings.json", "github.com/user/repo.git", "github.com/user/a.js", "application/vnd.api", "and/or", "src/", "src/*.ts", "npm run a/b.js", "https://x.dev/a.ts", "release/1.2", "//host/a.ts", "src/a.ts\n"])("leaves %s as code", (code) =>
		expect(codeFileRef(code)).toBeNull(),
	);
});
