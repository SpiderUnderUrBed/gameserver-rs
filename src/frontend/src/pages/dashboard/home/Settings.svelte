<script lang="ts">
	import { toast } from 'svelte-sonner';
	import { type Settings, type FileSystemDriver, type Filters, SettingsStore, type FilterModifyStructure } from '../../../lib/stores/settingsStore.svelte';
	import { onMount } from 'svelte';
	import { userStore } from '../../../lib/stores/usersStore.svelte';

	let showSyncWarningDialog: HTMLDialogElement;
	let syncDirection = $state<string | undefined>();

	let settingsStore = new SettingsStore();
	let showServerConsoleRunningDialog = $state<string | undefined>();
	let enabledNodesOnHomepage = $state<boolean | undefined> (false);
	let enabledStatsOnHomepage = $state<boolean | undefined>(false);
	let consoleEntryOnTop = $state<boolean | undefined>(false);
	let rconUrl = $state<string | undefined>();
	let rconPassword = $state<string | undefined>();
	let currentGlobalFilter = $state<Filters | undefined>();
	let fileSystemDriver = $state<FileSystemDriver | undefined>();
	let forceSandbox = $state<boolean>();
	let disableCustomServers = $state<boolean>();
	let statusType = $state<string>();

	let lock = $state<boolean | undefined> (false);
	let currentClientFilters = $state<Filters[]>(
		[{
			kind: "none"
		}]
	);

	let global_filters: FilterModifyStructure[] = $state([
		{
			name: "alternating line",
			kind: "alternating_line"
		},
		{
			name: "none",
			kind: "none"
		}
	]);


	let client_filter: FilterModifyStructure[] = $state([
		{
			name: "none",
			kind: "none"
		},
		{
			name: "terminal",
			kind: "terminal"
		},
		{
			name: "duplicates",
			kind: "duplicates"
		}
	]);


	let refreshSettings = async () => {
        // await settingsStore.getSettings().then((settings) => {
        //     settingsStore.currentSettings = { ...settingsStore.currentSettings, ...settings } as Settings;
        // })
		await settingsStore.loadGlobalSettings();
		settingsStore.loadUserSettingsLocally(); 

		enabledNodesOnHomepage = settingsStore.currentSettings?.enable_nodes_on_home_page;
		enabledStatsOnHomepage = settingsStore.currentSettings?.enable_statistics_on_home_page;
		showServerConsoleRunningDialog = settingsStore.currentSettings?.show_server_console_running_dialog;
		consoleEntryOnTop = settingsStore.currentSettings?.console_entry_on_top;
		rconUrl = settingsStore.currentSettings?.rcon_url;
		rconPassword = settingsStore.currentSettings?.rcon_password;
		currentGlobalFilter = settingsStore.currentSettings?.filter;
		currentClientFilters = settingsStore.currentSettings?.client_filter ?? [currentClientFilters[0]];
		forceSandbox = settingsStore.currentSettings?.force_sandbox;
		disableCustomServers = settingsStore.currentSettings?.disable_custom_servers;
	}

	let storeUserSettings = async () => {
		userStore.getOwnUser().then((user) => {
			if (user?.username) {
				userStore.editUser(user.username, "", user?.user_perms, settingsStore.getUserSettingsLocally()).then(() => {
					console.log("updated user settings")
				})
			}
		})
	}

	onMount(async () => {
		await refreshSettings();
	})

	// let trySettings = async () => {
	// 	let newSettings: Settings = {
	// 		show_server_console_running_dialog: showServerConsoleRunningDialog ?? "all",
	// 		enable_nodes_on_home_page: enabledNodesOnHomepage ?? false,
	// 		enable_statistics_on_home_page: enabledStatsOnHomepage ?? false,
	// 		console_entry_on_top: consoleEntryOnTop ?? false,
	// 		force_sandbox: forceSandbox ?? false,
	// 		file_system_driver: fileSystemDriver ?? { kind: "none" },
	// 		filter: currentGlobalFilter ?? { kind: "none" },
	// 		rcon_url: rconUrl ?? '',
	// 		rcon_password: rconPassword ?? '',
	// 		lock: false,
	// 		client_filter: currentClientFilters ?? {
	// 			kind: 'none'
	// 		},
	// 		disable_custom_servers: disableCustomServers ?? false
	// 	}
	// 	settingsStore.changeSettings(newSettings)
	// }
	let trySettings = async () => {
		let newSettings: Settings = {
			enable_nodes_on_home_page: enabledNodesOnHomepage ?? false,
			enable_statistics_on_home_page: enabledStatsOnHomepage ?? false,
			show_server_console_running_dialog: showServerConsoleRunningDialog ?? "all",
			console_entry_on_top: consoleEntryOnTop ?? false,
			force_sandbox: forceSandbox ?? false,
			file_system_driver: fileSystemDriver ?? { kind: "none" },
			filter: currentGlobalFilter ?? { kind: "none" },
			rcon_url: rconUrl ?? '',
			rcon_password: rconPassword ?? '',
			lock: false,
			client_filter: currentClientFilters ?? [{
				kind: 'none'
			}],
			disable_custom_servers: disableCustomServers ?? false,
			status_type: statusType ?? 'server-process'
		}

		settingsStore.changeSettings(newSettings)
		settingsStore.storeUserSettingsLocally();
		
		// settingsStore.loadGlobalSettings()
		// settingsStore.loadUserSettings();
		// await refreshSettings();
	}

	let saveSettings = async () => {
		userStore.getOwnUser().then(async (user) => {
			let newSettings: Settings = {
				enable_nodes_on_home_page: enabledNodesOnHomepage ?? false,
				enable_statistics_on_home_page: enabledStatsOnHomepage ?? false,
				show_server_console_running_dialog: showServerConsoleRunningDialog ?? "all",
				console_entry_on_top: consoleEntryOnTop ?? false,
				force_sandbox: forceSandbox ?? false,
				file_system_driver: fileSystemDriver ?? { kind: "none" },
				filter: currentGlobalFilter ?? { kind: "none" },
				rcon_url: rconUrl ?? '',
				rcon_password: rconPassword ?? '',
				lock: false,
				client_filter: currentClientFilters ?? [{
					kind: 'none'
				}],
				disable_custom_servers: disableCustomServers ?? false,
				status_type: statusType ?? 'server-process'
			}
			// TODO: try and impliment setting priority sync, or consider if i even want it
			// if (user?.timestamps.settings_last_modified != null) {
			// 	let old_modified_time = new Date(user?.timestamps.settings_last_modified);
			// 	let new_time = settingsStore.getLastLocalModifiedTimestamp();
			// 	if (new_time != null) {
			// 		let new_modified_time = new Date(new_time);
			// 		console.log(old_modified_time + " " + new_modified_time + " " + (old_modified_time.getTime() > new_modified_time.getTime()));
			// 		if (old_modified_time.getTime() < new_modified_time.getTime()){
			// 			showSyncWarningDialog.showModal();
			// 		}
			// 	} else {
			// 		showSyncWarningDialog.showModal();
			// 	}
			// 	console.log(old_modified_time);
			// } else {
			// 	console.log("no last modified time");
			// }

			settingsStore.changeSettings(newSettings)
			settingsStore.storeUserSettingsLocally();
			settingsStore.storeGlobalSettings();
			await storeUserSettings();
		})
	}

    async function handleSyncWarning(event: SubmitEvent) {
        try {
            if ((<HTMLButtonElement | null>event.submitter)?.value !== 'cancel') {
                // await serversStore.addServer(newServername, newProvider, newProvidertype, newLocation, newSandbox);
				if (syncDirection) {
					if (syncDirection == "server"){
						console.log("syncing to server");
					} else if (syncDirection == "local"){
						console.log("syncing to local")
					}	
				}
            }
        } finally {
            (<HTMLFormElement>event.target).reset();
			syncDirection = undefined;
        }
    }
</script>

<div class="flex-1 p-4">
	<h2 class="text-2xl font-bold mb-4">Settings</h2>
	<div class="card bg-base-100 shadow-md p-4">
		<h6 class="text-1xl font-bold mb-4"><b>Global</b></h6>
		<div>Rcon settings</div>
		<div>
		<div class="flex items-center w-96">
			<input bind:value={rconUrl} type="text" placeholder="RCON Url" class="input" />
			<input bind:value={rconPassword} type="text" placeholder="RCON password" class="input" />
		</div>
		</div>
		<div>Filters</div>
		<div>
			{#each global_filters as filter}
				<button onclick={() => currentGlobalFilter = { kind: filter.kind }} 
				class="btn"
				class:btn-primary={currentGlobalFilter?.kind === filter.kind}
				class:btn-ghost={currentGlobalFilter?.kind !== filter.kind}>{filter.name}</button>
			{/each}
		</div>
		<h5><b>Policy:</b></h5>
		<span class="h-2"></span>
		<div>Force the sandbox:</div>
		<div class="flex items-center w-32">
			<button class="btn btn-primary" class:btn-ghost={!forceSandbox} onclick={() => forceSandbox = true}>Enable</button>
			<button class="btn btn-error" class:btn-ghost={forceSandbox} onclick={() => forceSandbox = false}>Disable</button>
		</div>
		<div>Custom servers:</div>
		<div class="flex items-center w-32">
			<button class="btn btn-error" class:btn-ghost={!disableCustomServers} onclick={() => disableCustomServers = true}>Disable</button>
			<button class="btn btn-primary" class:btn-ghost={disableCustomServers} onclick={() => disableCustomServers = false}>Enable</button>
		</div>
	</div>
	<div class="card bg-base-100 shadow-md p-4">
		<div>
			<h6 class="text-1xl font-bold mb-4">Session</h6>
			<div>Lock</div>
			<div class="flex items-center w-32">
				<button class="btn btn-primary" class:btn-ghost={!lock} onclick={() => lock = true}>Enable</button>
				<button class="btn btn-error" class:btn-ghost={lock} onclick={() => lock = false}>Disable</button>
			</div>
		</div>
	</div>
	<div class="card bg-base-100 shadow-md p-4">
		<div>
			<h6 class="text-1xl font-bold mb-4">User</h6>
			<div>Client filters</div>
			<div>
				{#each client_filter as filter}
					<button 
						onclick={() => {
							const index = currentClientFilters?.findIndex(f => f.kind === filter.kind) ?? -1;
							if (index === -1) {
								currentClientFilters = [...(currentClientFilters ?? []), { kind: filter.kind }];
							} else {
								currentClientFilters = currentClientFilters?.filter(f => f.kind !== filter.kind);
							}
						}} 
						class="btn"
						class:btn-primary={currentClientFilters?.some(f => f.kind === filter.kind)}
						class:btn-ghost={!currentClientFilters?.some(f => f.kind === filter.kind)}
					>{filter.name}</button>
				{/each}
				<br>
			</div>
			<div>Enable nodes on homepage?</div>
			<div class="flex items-center w-32">
				<button class="btn btn-primary" class:btn-ghost={!enabledNodesOnHomepage} onclick={() => enabledNodesOnHomepage = true}>Enable</button>
				<button class="btn btn-error" class:btn-ghost={enabledNodesOnHomepage} onclick={() => enabledNodesOnHomepage = false}>disable</button>
			</div>
			<div>Enable statistics on homepage?</div>
			<div class="flex items-center w-32">
				<button class="btn btn-primary" class:btn-ghost={!enabledStatsOnHomepage} onclick={() => enabledStatsOnHomepage = true}>Enable</button>
				<button class="btn btn-error" class:btn-ghost={enabledStatsOnHomepage} onclick={() => enabledStatsOnHomepage = false}>disable</button>
			</div>
			<div>Enable console entry on:</div>
			<div class="flex items-center w-32">
				<button class="btn btn-primary" class:btn-ghost={!consoleEntryOnTop} onclick={() => consoleEntryOnTop = true}>Top</button>
				<button class="btn btn-error" class:btn-ghost={consoleEntryOnTop} onclick={() => consoleEntryOnTop = false}>Bottom</button>
			</div>
			<div>Show 'server is already active' dialog:</div>
			<div class="flex items-center w-32">
				<button class="btn btn-primary" class:btn-ghost={showServerConsoleRunningDialog != "all"} onclick={() => showServerConsoleRunningDialog = "all"}>Both at once</button>
				<button class="btn btn-primary" class:btn-ghost={showServerConsoleRunningDialog != "console"} onclick={() => showServerConsoleRunningDialog = "console"}>Console running</button>
				<button class="btn btn-primary" class:btn-ghost={showServerConsoleRunningDialog != "process"} onclick={() => showServerConsoleRunningDialog = "process"}>Process running</button>
			</div>
			<!-- <span class="h-2"></span> -->
		</div>
	</div>
	<div class="card flex flex-row items-center w-45 gap-2 bg-base-100 shadow-md p-4">
		<!-- <button class="btn btn-primary" onclick={trySettings}>Try</button> -->
		<button class="btn btn-primary" onclick={trySettings}>Try</button>
		<button class="btn btn-primary" onclick={saveSettings}>Save</button>
	</div>
</div>

<dialog class="modal" bind:this={showSyncWarningDialog}>
    <div class="modal-box">
        <h3 class="font-bold text-lg">Sync Server</h3>
        <form onsubmit={handleSyncWarning} method="dialog" class="fieldset p-4">
			<button class="btn btn-primary" onclick={() => syncDirection = "server"}>Server</button>
			<button class="btn btn-primary" onclick={() => syncDirection = "local"}>Local</button>
            <div class="modal-action">
                <button class="btn btn-ghost btn-error" type="submit" value="cancel" formnovalidate>
                    Cancel
                </button>
            </div>
        </form>
    </div>
</dialog>
