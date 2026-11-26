<script lang="ts">
	import type { HTMLAttributes } from 'svelte/elements';
	import { httpClient } from '../../lib/utils/http';
	import { message } from 'valibot';
	import { auth } from '../../lib/auth/auth.svelte';
	import { get, writable } from 'svelte/store';
	import { statusStore, statusType } from '../../lib/stores/serverConsoleStore.svelte';
	import { onMount } from 'svelte';
	import { UserStore, userStore, type UserSettings } from '../../lib/stores/usersStore.svelte';
	import { SettingsStore } from '../../lib/stores/settingsStore.svelte';
	let changeStatusDialog: HTMLDialogElement;

	let settingsStore = new SettingsStore();
	let currentStatusType: 'node-status' | 'server-keyword' | 'server-process' | 'manual-click' = $state('server-process');
	let selectedStatusType: 'node-status' | 'server-keyword' | 'server-process' | 'manual-click' = $state('server-process');

	let changeStatus = async () => {
		try {
			statusType.set(selectedStatusType);
			userStore.getOwnUser().then(async (user) => {
				if (user){
					const newSettings: UserSettings = {
						...user.settings,
						status_type: selectedStatusType
					};
					settingsStore.changeUserSettings(newSettings);
					settingsStore.storeUserSettingsLocally();
					
					userStore.editUser(user.username, "", user?.user_perms, newSettings).then(() => {
						console.log('updated status settings');
					})

					currentStatusType = selectedStatusType;
				}
			})
		} catch (e) {
			console.error(e);
		}
	}
	let loadStatus = async () => {
		try {
			let settings: UserSettings = settingsStore.getUserSettingsLocally();
			selectedStatusType = settings.status_type;
			currentStatusType = settings.status_type;
			statusType.set(settings.status_type);
		} catch (e) {
			console.error(e);
		}
	}

	onMount(() => {
		loadStatus();
	})

	const {
		...props
	}: HTMLAttributes<HTMLDivElement> = $props();

</script>

<button onclick={() => changeStatusDialog.show()} class={['inline-grid *:[grid-area:1/1]', 'pointer-cursor', props.class]}>
	{#if currentStatusType !== "manual-click"}
		{#if $statusStore == 'up'}
			<div class="status status-lg status-success animate-bounce"></div>
		{:else if $statusStore === 'down'}
			<div class="status status-lg status-error animate-ping"></div>
			<div class="status status-lg status-error"></div>
		{:else}
			<div class="status status-lg"></div>
		{/if}
	{:else}
		<div class="status status-lg"></div>
	{/if}
</button>

<dialog id="change-status" bind:this={changeStatusDialog} class="modal">
	<form onsubmit={changeStatus} method="dialog">
		<div class="bg-base-100 rounded">
			<div class="modal-action">
				<div class="flex flex-col">
					<div class="p-4 fieldset">
						Currently: {currentStatusType}
					</div>
					<br>
					<div class="p-4 fieldset">
							<label for="selected_status">Selected Status:</label>
							<select id="selected_status" bind:value={selectedStatusType}>
								<option value="node-status">Node status</option>
								<option value="server-keyword">Server keyword</option>
								<option value="server-process">Server process</option>
								<option value="manual-click">Clicked manually</option>
							</select>
					</div>
				</div>
			</div>
			<br>
			<div class="py-4 p-2">
				<button class="btn btn-ghost btn-error" type="submit" value="cancel" formnovalidate>
					Cancel
				</button>
				<button class="btn btn-primary" type="submit">Save</button>
			</div>
		</div>
	</form>
</dialog>