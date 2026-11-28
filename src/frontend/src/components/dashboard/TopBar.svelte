<script lang="ts">
	import { serverConsole, type ConsoleData } from '../../lib/stores/serverConsoleStore.svelte';
	import { SettingsStore } from '../../lib/stores/settingsStore.svelte';

	import Status from './Status.svelte';
	import { onMount } from 'svelte';

	let settings = new SettingsStore();

	let consoleActive = $state<ConsoleData | undefined>(undefined);

	const dialogSetting = $derived(settings.currentSettings.show_server_console_running_dialog);

	const showServerWarningForConsole = $derived(
	(dialogSetting === 'all' || dialogSetting === 'console')
		&& (consoleActive?.console_active ?? false)
	);

	const showServerWarningForActive = $derived(
	(dialogSetting === 'all' || dialogSetting === 'server')
		&& (consoleActive?.server_status ?? false)
	);
		
	let currentStatus = 'unknown';

	onMount(() => {
		settings.loadUserSettingsLocally();
		serverConsole.getStatusEvent('server-process').then(event => {
			event.subscribe(status => {
				if (status != currentStatus){
					currentStatus = status;
					(async () => {
						consoleActive = await serverConsole.consoleActive();
					})();
				}
			})
		})
	})

	// onMount(() => {
	// 	(async () => {
	// 		consoleActive = await serverConsole.consoleActive();
	// 	})();
	// })
</script>

<div class="bg-base-100 flex flex-col rounded p-2 gap-2">
	<div class="flex flex-row gap-2 items-center overflow-x-auto">
		<Status
			//status={serverConsole.statusIndicator}
			aria-label="Server Status"
			data-tip="Server Status"
			class="tooltip p-4"
		/>

		<button class="btn" commandfor="create-server-dialog" command="show-modal">Create Server</button
		>
		<button class="btn" commandfor="delete-server-dialog" command="show-modal">
			Delete Server
		</button>

		{#if showServerWarningForConsole || showServerWarningForActive}
			<button class="btn btn-error" commandfor="warn-start-server-dialog" command="show-modal">Start Server</button>
		{:else}
			<button class="btn" onclick={() => serverConsole.startServer()}>Start Server</button>
		{/if}
		<button class="btn" onclick={() => serverConsole.stopServer()}>Stop Server</button>
		<button class="btn" commandfor="configure-server-dialog" command="show-modal">
			Configure Server
		</button>

		<!-- TODO: consider if i want a raw output button -->
		<!-- <button class="btn raw-toggle-button" onclick={() => serverConsole.toggleRaw()}>
			Raw Output: {serverConsole.rawOutputEnabled ? 'ON' : 'OFF'}
		</button> -->
		<button class="btn" commandfor="add-node-dialog" command="show-modal">Add Node</button>
		<button class="btn"  commandfor="switch-node-dialog" command="show-modal">Switch node ({serverConsole.selectedNode ?? 'None'})</button>
		<button class="btn" commandfor="delete-node-dialog" command="show-modal">Delete node</button>
	</div>


</div>