import { ICON_BY_EXTENSION, ICON_BY_NAME } from "./file-icon-data";

/** Files the copied set has no icon for. */
const MORE_NAMES: Record<string, string> = { "cargo.toml": "rust", "cargo.lock": "rust", "rust-toolchain.toml": "rust" };
const MORE_EXTENSIONS: Record<string, string> = { toml: "text", lock: "text" };

/** The icon in FILE_ICONS for a file, by its name; `default` for a kind without one. */
export function fileIconName(path: string): string {
	const name = path.slice(path.lastIndexOf("/") + 1).toLowerCase();
	const find = (icons: Record<string, string>, key: string) => (Object.hasOwn(icons, key) ? icons[key] : undefined);
	const named = find(ICON_BY_NAME, name) ?? find(MORE_NAMES, name);
	if (named) return named;
	for (let dot = name.indexOf("."); dot >= 0; dot = name.indexOf(".", dot + 1)) {
		const extension = name.slice(dot + 1);
		const icon = find(ICON_BY_EXTENSION, extension) ?? find(MORE_EXTENSIONS, extension);
		if (icon) return icon;
	}
	return "default";
}
