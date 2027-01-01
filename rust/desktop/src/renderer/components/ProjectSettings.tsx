import { useEffect, useState } from "react";
import { Select } from "@/components/ui/select";
import type { Project, ProjectSettings } from "../../shared/bridge";
import { daemonOf } from "../../shared/daemon-ids";
import { useDaemons, useProjects } from "../hooks";
import { api } from "../lib/api";
import { firstHarness, useChatDefaults } from "../lib/chat-defaults";
import { harnessName } from "../lib/composer-settings";
import { agentOptions } from "./ChatSettings";
import { SettingsError, SettingsGroup, SettingsRow, SettingsScope, TextRow, WideTextRow } from "./SettingsRows";

/** Settings → Projects: where one project's chats start from, and what their worktrees need. */
export function ProjectsSection({ projectId, onProjectChange }: { projectId: string | null; onProjectChange: (id: string) => void }) {
	const daemons = useDaemons();
	const { projects, settled } = useProjects(daemons);
	const summary = projects.find((p) => p.id === projectId) ?? projects[0];
	if (!summary) return settled ? <p className="px-(--settings-row-inset) text-control text-settings-muted">Add a project first, from the sidebar.</p> : null;
	const several = (daemons?.length ?? 0) > 1;
	const options = projects.map((p) => {
		const where = several ? daemons?.find((d) => d.id === daemonOf(p.id))?.label : undefined;
		return { value: p.id, label: where ? `${p.name} · ${where}` : p.name };
	});
	return (
		<>
			<SettingsScope label="Project" value={summary.id} options={options} onValueChange={onProjectChange} />
			<OneProject key={summary.id} id={summary.id} />
		</>
	);
}

function OneProject({ id }: { id: string }) {
	const appDefault = harnessName(firstHarness(useChatDefaults()));
	const [project, setProject] = useState<Project | null>(null);
	const [error, setError] = useState<string | null>(null);
	useEffect(() => {
		let live = true;
		void api.getProject(id).then((res) => {
			if (!live) return;
			if (res.ok) setProject(res.data.project);
			else setError(res.error.message);
		});
		return () => {
			live = false;
		};
	}, [id]);
	const save = async (change: Partial<ProjectSettings>): Promise<string | null> => {
		const res = await api.updateProjectSettings(id, change);
		if (!res.ok) return res.error.message;
		setProject(res.data.project);
		return null;
	};
	if (!project) return error ? <SettingsError>{error}</SettingsError> : null;
	const { settings } = project;
	if (!settings) return <p className="px-(--settings-row-inset) text-control text-settings-muted">orc on this project's server is too old for project settings. Update it to change them.</p>;
	return (
		<>
			<SettingsGroup title="New chats">
				<SettingsRow label="Agent">
					<Select
						label="Agent"
						value={settings.agent}
						options={[{ value: "", label: `Default (${appDefault})` }, ...agentOptions()]}
						onValueChange={(agent) => void save({ agent }).then(setError)}
					/>
				</SettingsRow>
				<TextRow
					label="Start from branch"
					description={project.folderMissing ? "The project's folder is missing." : "Leave it empty for the repository's default."}
					value={settings.baseBranch}
					placeholder={project.defaultBranch === "auto" ? "Default branch" : project.defaultBranch}
					maxLength={200}
					disabled={project.folderMissing}
					onSave={(baseBranch) => save({ baseBranch })}
				/>
			</SettingsGroup>
			{error ? <SettingsError>{error}</SettingsError> : null}
			<SettingsGroup title="New worktrees">
				<WideTextRow
					label="Setup command"
					description="Runs in each new worktree before the agent starts. If it fails, the chat says so and starts anyway."
					value={settings.setupCommand}
					placeholder="e.g. npm ci"
					maxLength={4000}
					onSave={(setupCommand) => save({ setupCommand })}
				/>
				<WideTextRow
					label="Ignored files to copy"
					description="One per line, copied from the project's folder. A worktree only has what git tracks, so list what it needs besides."
					value={settings.copyFiles.join("\n")}
					placeholder="e.g. .env"
					lines={3}
					onSave={(text) => save({ copyFiles: text.split("\n") })}
				/>
			</SettingsGroup>
		</>
	);
}
