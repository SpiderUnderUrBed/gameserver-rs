import { httpClient } from '../utils/http';

export interface Server {
	servername: string;
}

export interface ServerMetadata {
	start_keyword: null | string,
	stop_keyword: null | string
}

export interface FullServer {
	servername: string;
	provider: string;
	providertype: string;
	location: string;
	sandbox: boolean;
	created: boolean,
	node: string; 
	server_metadata: ServerMetadata
}
export class ServersStore {
	public servers = $state<Server[]>([]);
	public selectedServer = $state<string | undefined>();
	public loading = $state(false);
	public error = $state<string | null>(null);

	public init(basePath = '') {
		this.getOwnServer().then((server) => {
			this.selectedServer = server?.servername;
		});
	}

	public async fetchServers() {
		this.loading = true;
		this.error = null;
		try {
			const response = await httpClient
				.get('/api/servers')
				.json<{ list: { kind: string; data: Server[] } }>();
			this.servers = response.list.data;
		} catch (err) {
			this.error = 'Failed to fetch servers';
			console.error(err);
		} finally {
			this.loading = false;
		}
	}

	public async addServer(
		servername: string,
		provider: string,
		providertype: string,
		location: string,
		sandbox: boolean,
		create: boolean,
		node: string,
	) {
		this.error = null;
		try {
			await httpClient.post('/api/addserver', {
				json: {
					servername,
					provider,
					providertype,
					location,
					node,
					sandbox,
					create,
					server_metadata: {}
				}
			});
			await this.fetchServers();
		} catch (err) {
			this.error = 'Failed to add server';
			console.error(err);
		}
	}

	public async setServer(servername: string){
		try {
			let response = await httpClient.post(`/api/setserver`, {
				json: {
					element: {
						kind: "String",
						data: servername
					},
					jwt: "",
					require_auth: true

				}
			});
			if (response.ok) {
				this.selectedServer = servername;
			}
		} catch (e) {
			console.error(e);
		}
	}

	public async fetchOwnServer(){
		this.getOwnServer().then((server) => {
			this.selectedServer = server?.servername;
		})
	}

	public async getOwnServer(): Promise<FullServer | undefined> {
		try {
			return await httpClient.post('/api/getserver', { 
				json: { 
					element: ""
				} 
			}).json<FullServer>();
		} catch (err) {
			this.error = 'Failed to get own server';
			console.error(err);
		}
	}

	public async initServer() {
		try {
			await httpClient.post('/api/initserver');
		} catch (err){
			this.error = 'Failed to init server';
			console.error(err);
		}
	}

	public async deleteServer(servername: string = '', authcode: string = '0', delete_server_files: boolean = false) {
		console.log("deleting current server");
		try {
			await httpClient.post('/api/deleteserver', { 
				json: { 
					type: 'command', 
					message: servername, 
					authcode, 
					metadata: {
						kind: "DeleteServer",
						data: delete_server_files
					} 
				} 
			});
			console.log("Success");
		} catch (err) {
			console.error(err);
		}
	}
}

export const serversStore = new ServersStore();
