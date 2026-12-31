<script lang="ts">
	import { serverConsole } from '../../../lib/stores/serverConsoleStore.svelte';
	import { serversStore } from '../../../lib/stores/serversStore.svelte';
	import ConsolePanel from '../../../components/dashboard/ConsolePanel.svelte';
	import TopBar from '../../../components/dashboard/TopBar.svelte';
	import { type Settings, SettingsStore } from '../../../lib/stores/settingsStore.svelte';
	import StatisticsBar from '../../../components/dashboard/StatisticsBar.svelte';
	import { NodesStore } from '../../../lib/stores/nodesStore.svelte';
	import { onMount } from 'svelte';
	import { writable } from 'svelte/store';
	import { showNodeDialog, showServerDialog, showNodeHealthDialog } from './dialogs';
	import { integrationsStore, type Integration } from '../../../lib/stores/integrationsStore.svelte';
	import Minecraft from './integrations/Minecraft.svelte';
	import ConsoleInput from '../../../components/dashboard/ConsoleInput.svelte';
	import { httpClient } from '../../../lib/utils/http';
	import * as v from 'valibot';
	import { parse } from 'svelte/compiler';
	import { userStore, type UserSettings } from '../../../lib/stores/usersStore.svelte';
	import { nodesStore } from '../../../lib/stores/nodesStore.svelte';

	let store = new SettingsStore();
	let settings = $state<Settings | undefined>({
		enable_statistics_on_home_page: false,
		enable_nodes_on_home_page: false,
		console_entry_on_top: true,
		file_system_driver: {
			kind: 'tcp'
		},
		filter: {
			kind: 'none'
		},
		rcon_url: '',
		rcon_password: '',
		lock: false,
		client_filter: [{
			kind: 'none'
		}],
		force_sandbox: false,
		disable_custom_servers: false,
		show_server_console_running_dialog: '',
		status_type: 'server-process'
	})

	let refreshSettings = async () => {
        await store.getSettings().then((settings) => {
            store.currentSettings = { ...store.currentSettings, ...settings } as Settings;
        })
		store.loadUserSettingsLocally(); 
	}

	onMount(async () => {
		await refreshSettings();
		settings = await store.getSettings();
		serverConsole.filters = settings?.client_filter;
		await fetchServers();
		await fetchNodes();
		await integrationsStore.fetchIntegrations();
	});


	type NodeData = {
		nodename: string;
		ip: string;
		nodetype?: string;
		nodestatus?: { kind: string; data: unknown };
	};

	type ServerData = {
		servername: string
		provider: string,
		providertype: string,
		location: string,
		node: NodeData,
		sandbox: boolean
	}

	const SimpleMessage = v.object({
		message: v.string(),
	});

	let servers: ServerData[] = $state([]);

	let serverName = $state('');
	let serverLocation = $state('');
	let serverProvider = $state('minecraft');
	let serverSandbox = $state(true);
	let serverCreate = $state(true);
	let deleteServerFiles = $state(false);

	let nodes: NodeData[] = $state([]);
	
	let selectedNodeName = $state('');
	let selectedServerName = $state(serversStore.selectedServer ?? '');

	let nodeName = $state('');
	let nodeIp = $state('');
	let nodeType = $state('Custom');
	let switchNodeId = $state('');

	let nodeStatus = $state('');

	let showServerConsoleRunningDialogSelected = $state('all');

	const fetchNodes = async () => {
		serverConsole.fetchNodes().then((node_list) => {
			nodes = node_list;
		})
	}
	const fetchServers = async () => {
		let server_list = await serverConsole.fetchServers();
		if (server_list){
			if (server_list) {
				servers = server_list;
			}
		}
	}

	const submitCreateServer = async (event: SubmitEvent) => {
		if ((<HTMLButtonElement | null>event.submitter)?.value !== 'cancel') {
			nodesStore.getCurrentNode().then(async (node) => {
				await serverConsole.createDefaultServer(
					serverName,
					serverProvider,
					'', // server type: missing
					serverLocation,
					serverSandbox,
					serverCreate,
					node?.nodename as string
				);
			}).finally(() => {
				(<HTMLFormElement>event.target).reset();
			});
		}
		fetchServers();	
	};

	const submitInitServer = async (event: SubmitEvent) => {
		if ((<HTMLButtonElement | null>event.submitter)?.value !== 'cancel') {
			await serversStore.initServer();
		}
	}

	const configureServer = async (event: SubmitEvent) => {
		if ((<HTMLButtonElement | null>event.submitter)?.value === 'cancel') return;
			await serversStore.setServer(selectedServerName);
	}
	const deleteNode = async (event: SubmitEvent) => {
		if ((<HTMLButtonElement | null>event.submitter)?.value !== 'cancel') {
			//selectedNodeName
			await serverConsole.deleteNode(selectedNodeName, nodeIp, nodeType);
			nodeName = '';
			nodeIp = '';
			nodeType = 'Custom';
			fetchNodes();
		}
	}

	const submitAddNode = async (event: SubmitEvent) => {
		if ((<HTMLButtonElement | null>event.submitter)?.value === 'cancel') return;
		await serverConsole.addNode(nodeName, nodeIp, nodeType);
		nodeName = '';
		nodeIp = '';
		nodeType = 'Custom';
		fetchNodes();
	};

	const switchNode = async (event: SubmitEvent) => {
		if ((<HTMLButtonElement | null>event.submitter)?.value === 'cancel') return;
		serverConsole.changeNode(serverName, switchNodeId)
	}

	const deleteServer = async (event: SubmitEvent) => {
		if ((<HTMLButtonElement | null>event.submitter)?.value === 'cancel') return;
		serverConsole.addConsoleEntry({
			type: 'output',
			text: 'Delete server request executed',
			count: 0
		});	
		await serverConsole.deleteServer(selectedServerName, '0', deleteServerFiles);
		await fetchServers();
		(<HTMLFormElement>event.target).reset();
	};

	const startServerAndSave = async (event: SubmitEvent) => {
		userStore.getOwnUser().then(async (user) => {
			if (user){
				const newSettings: UserSettings = {
					...user.settings,
					show_server_console_running_dialog: showServerConsoleRunningDialogSelected
				};
				store.changeUserSettings(newSettings);
				store.storeUserSettingsLocally();
				
				userStore.editUser(user.username, "", user?.user_perms, newSettings).then(() => {
					console.log('updated status settings');
				})
			}
		});

		if ((<HTMLButtonElement | null>event.submitter)?.value === 'cancel') return;
		serverConsole.startServer()
	}

	// For modals I want to override everything i use showModal rather than trying to set one to false and the other to true
	// which causes issues with the DOM
	$effect(() => {
		if ($showNodeDialog) {
			document.querySelector<HTMLDialogElement>("#switch-node-dialog")?.showModal();
		} else {
			document.querySelector<HTMLDialogElement>("#switch-node-dialog")?.close();
		}
	});

	$effect(() => {
		if ($showNodeHealthDialog) {
			setTimeout(() => {
				document.querySelector<HTMLDialogElement>("#node-health-dialog")?.showModal();
			}, 0);
		} else {
			document.querySelector<HTMLDialogElement>("#node-health-dialog")?.close();
		}
	});

	serverConsole.currentWsEntry.subscribe((entry) => {
		try {
			const parsed_entry = JSON.parse(entry);
			const parse_result = v.safeParse(SimpleMessage, parsed_entry)
			if (parse_result.success){
				if (parse_result.output.message == "pong"){
					setTimeout(() => 
					nodeStatus = "Respoded with: " + parse_result.output.message
					, 0)
				}
			}
		} catch (e) {

		}
	})
	
	// Use regular functions here because I am not passing in a event 
	// also I will use a fetch here instead of a dedicated store because a dedicated store is just not needed
	async function pingCurrentNode(){
		try {
			let res = await httpClient.post("/api/ping", {
				json: {
					type: "",
					message: "",
					authcode: "0"
				}
			});
			if (res.ok){
				nodeStatus = "Sent ping successfully, awaiting response.."
			}
		} catch (e) {
			console.error(e);
		}
	}
</script>

<TopBar />
{#if settings?.enable_nodes_on_home_page == true}
{@render nodesBar()}
{/if}
{#each integrationsStore.integrations as intergration}
	<div class="bg-base-100 flex flex-col rounded p-2 gap-2">
		{@render intergrationsBar(intergration)}
	</div>
{/each}
{#if settings?.console_entry_on_top == true}
<ConsoleInput></ConsoleInput>
{/if}
<ConsolePanel />
{#if settings?.console_entry_on_top == false}
<ConsoleInput></ConsoleInput>
{/if}
{#if settings?.enable_statistics_on_home_page == true}
{@render statisticsBar()}
{/if}

{#snippet nodesBar()}
	<!-- <h1>test1</h1> -->
	 <div class="card bg-base-100 shadow-md p-4 flex flex-row gap-2">
		{#each nodes as node}
			<div>{node.nodename}</div>
		{/each}
	</div>
{/snippet}
{#snippet statisticsBar()}
	<StatisticsBar></StatisticsBar>
{/snippet}

{#snippet intergrationsBar(intergration: Integration)}
	{#if intergration.type.kind == "minecraft"}
		<Minecraft integration={intergration} ></Minecraft>
	{/if}
{/snippet}

<!-- I dont properly use forms to make the json object, maybe consider using forms as intended or dont use it?? -->
<!-- Form is used because its easy to cancel -->
<!-- Also as intended only use it when the user modifies data, not for statuses obviously -->
<dialog id="delete-node-dialog" class="modal">
	<form onsubmit={deleteNode} method="dialog">
		<div class="bg-base-100 rounded">
			<div class="p-4 fieldset">
				<label for="selected_node">Select node</label>
				<select bind:value={selectedNodeName} id="selected_node" class="select">
					<option selected value={nodeName}>{nodeName}</option>
					{#each nodes as node}
						{#if (node.nodename != nodeName)}
							<option value={node.nodename}>{node.nodename}</option>
						{/if}
					{/each}	
				</select>
			</div>
			<div class="modal-action">
				<button class="btn btn-ghost btn-error" type="submit" value="cancel" formnovalidate>
					Cancel
				</button>
				<button class="btn btn-primary" type="submit">Delete</button>
			</div>
		</div>
	</form>
</dialog>
<dialog id="node-health-dialog" class="modal" onclose={() => showNodeHealthDialog.set(false)}>
  <div class="modal-box">
    <button class="btn cursor-pointer" onclick={pingCurrentNode}>Ping current node?</button>
    {#if nodeStatus != ''}
      <div class="bg-base-100 mt-4">
        {nodeStatus}
      </div>
    {/if}
    <div class="modal-action">
      <form method="dialog">
        <button class="btn btn-ghost btn-error">Cancel</button>
      </form>
    </div>
  </div>
</dialog>
<dialog id="create-server-dialog" class="modal">
	<form onsubmit={submitCreateServer} method="dialog" class="modal-box">
		<h3 class="text-lg font-bold">Create Server</h3>

		<div class="p-4 fieldset">
			<label for="server_type" class="label">Server Type</label>
			<select id="server_type" bind:value={serverProvider} class="select">
                 <option value="custom">Custom</option>
					<option value="minecraft">Vanilla Minecraft</option>
					<option value="spigot">Spigot Minecraft</option>
					<option value="neoforge">Neoforge Minecraft</option>
					<option value="purpur">Purpur Minecraft</option>
					<option value="velocity">Velocity Minecraft</option>
			</select>

			<label for="server_name" class="label">Server Name</label>
			<input
				type="text"
				class="input"
				id="server_name"
				placeholder="Server name"
				bind:value={serverName}
			/>

			<label for="server_location" class="label">Server Location</label>
			<input
				id="server_location"
				class="input"
				type="text"
				placeholder="Server location"
				bind:value={serverLocation}
			/>

			<label class="label mt-4">
				<input type="checkbox" class="checkbox" bind:checked={serverSandbox} /> Enable sandbox?
			</label>

			<label class="label mt-4">
				<input type="checkbox" class="checkbox" bind:checked={serverCreate} /> Auto create?
			</label>
		</div>

		<div class="modal-action">
			<button class="btn btn-ghost btn-error" type="submit" value="cancel" formnovalidate>
				Cancel
			</button>
			<button class="btn btn-primary" type="submit">Server</button>
		</div>
	</form>
</dialog>
<dialog id="init-server-dialog" class="modal">
	<form onsubmit={submitInitServer} method="dialog" class="modal-box">
		<h3 class="text-lg font-bold">Init Server</h3>
		<div class="modal-action">
			<button class="btn btn-ghost btn-error" type="submit" value="cancel" formnovalidate>
				Cancel
			</button>
			<button class="btn btn-primary" type="submit">Initialize</button>
		</div>
	</form>
</dialog>
<dialog open={$showServerDialog} id="configure-server-dialog" class="modal">
	<form
		onsubmit={configureServer}
		method="dialog"
		class="modal-box"
	>
		<h3 class="font-semibold text-lg">Configure Server</h3>

		<div class="p-4">
			<p>Current server: {serversStore.selectedServer ?? 'none'}</p>
			<br>
			<label for="servers_selection"><p>Select server:</p></label>
			<select id="servers_selection" bind:value={selectedServerName}>
				{#each servers as server}
					<option value={server.servername}>{server.servername}</option>
				{/each}
			</select>
		</div>

		<div class="modal-action">
			<button class="btn btn-ghost btn-error" type="submit" value="cancel" formnovalidate>
				Cancel
			</button>
			<button class="btn btn-primary" type="submit">Confirm</button>
		</div>
	</form>
</dialog>

<dialog id="add-node-dialog" class="modal">
	<form onsubmit={submitAddNode} method="dialog" class="modal-box">
		<h3 class="font-semibold text-lg">Add Node</h3>

		<div class="p-4 fieldset">
			<label class="label" for="node_name">Node name</label>
			<input class="input" type="text" bind:value={nodeName} id="node_name" />

			<label class="label" for="node_ip">Node IP</label>
			<input class="input" type="text" bind:value={nodeIp} id="node_ip" />

			<label class="label" for="node_type"> Node type </label>
			<select bind:value={nodeType} class="select" id="node_type">
				<option value="Main">Initial gameserver</option>
				<option value="Custom">Custom</option>
			</select>
		</div>

		<div class="modal-action">
			<button class="btn btn-ghost btn-error" type="submit" value="cancel" formnovalidate>
				Cancel
			</button>
			<button class="btn btn-primary" type="submit">Confirm</button>
		</div>
	</form>
</dialog>

<dialog id="delete-server-dialog" class="modal">
	<form
		onsubmit={deleteServer}
		method="dialog"
		class="modal-box"
	>
		<h3 class="font-semibold text-lg">Delete Server</h3>

		<div class="p-4">
			<p>WARNING: This action is irreversable</p>
		
		<label for="servers_selection"><p>Select server:</p></label>
		<select id="servers_selection" bind:value={selectedServerName}>
			{#each servers as server}
				<option value={server.servername}>{server.servername}</option>
			{/each}
		</select>
		<br>
		<br>
		<input type="checkbox" class="checkbox" bind:checked={deleteServerFiles} /> Delete server files?
		</div>

		<div class="modal-action">
			<button onclick={() => deleteServerFiles = false} class="btn btn-ghost btn-error" type="submit" value="cancel" formnovalidate>
				Cancel
			</button>
			<button class="btn btn-primary" type="submit">I am sure</button>
		</div>
	</form>
</dialog>

<dialog id="switch-node-dialog" class="modal" onclose={() => showNodeDialog.set(false)}>
	<form 
		onsubmit={switchNode}
		method="dialog"
		class="modal-box"
	>
		<h3 class="font-semibold text-lg">Switch server's node</h3>

		<div class="p-4 fieldset">
			<label class="label" for="node_name">Node name</label>

			{#if serverConsole.nodes}
				<select bind:value={switchNodeId} class="select" id="node_name">
					{#each nodes as node}
						<option value={node.nodename} selected={serverConsole.selectedNode === node.nodename}>{node.nodename}</option>
					{/each}
				</select>
			{:else}
				<p class="italic px-2">No nodes</p>
			{/if}
		</div>

		<!-- I think i need to set the type button so that it is not treated like a form element -->
		<!-- incase i want to use it diffrently, should verify -->
		<button class="cursor-pointer btn" type="button" onclick={() => {
			showNodeHealthDialog.set(true)
			showNodeDialog.set(false);
		}}>
			Show node health menu
		</button>

		<div class="modal-action">
			<button class="btn btn-ghost btn-error" type="submit" value="cancel" formnovalidate>
				Cancel
			</button>
			<button class="btn btn-primary" type="submit">Submit</button>
		</div>
	</form>
</dialog>

<dialog class="modal" id="warn-start-server-dialog">
	<form onsubmit={startServerAndSave} method="dialog" class="modal-box">
		<h3 class="font-bold text-lg">Warning:</h3>
        <h4 class="text-lg">The server is either running or the console is active, continue?</h4>

		<h2>warning settings</h2>
		<select bind:value={showServerConsoleRunningDialogSelected} class="select">
			<option value='all'>all</option>
			<option value='console'>console</option>
			<option value='server'>server</option>
			<option value='none'>none</option>
		</select>

		<div class="modal-action">
			<button class="btn btn-ghost btn-error" type="submit" value="cancel" formnovalidate>
				Cancel
			</button>
			<button type="submit" class="btn btn-primary">Start anyways</button>
		</div>
	</form>
</dialog>
