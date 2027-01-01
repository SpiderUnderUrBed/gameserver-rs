import { httpClient } from '../utils/http';

export interface Node {
	nodename: string;
}

type NodeTimestamps = {
	servers_last_modified: string
}
type NodeData = {
	nodename: string;
	ip: string;
	nodetype?: string;
	node_enabled?: { kind: string; data: unknown };
	servers: string[],
	timestamps: NodeTimestamps,
	k8s_type: string
};

export class NodesStore {
	public nodes = $state<Node[]>([]);
	public loading = $state(false);
	public error = $state<string | null>(null);

	public async fetchNodes() {
		this.loading = true;
		this.error = null;
		try {
			const response = await httpClient
				.get('/api/nodes')
				.json<{ list: Node[] }>();
			this.nodes = response.list;
		} catch (err) {
			this.error = 'Failed to fetch nodes';
			console.error(err);
		} finally {
			this.loading = false;
		}
	}

	public async getCurrentNode() : Promise<Node | undefined> {
		try {
			const resp = await httpClient.get(`/api/getcurrentnode`).json<NodeData>();
			return resp;
		} catch (err) {
			return undefined;
		}
	}
	
	public async addNode(nodename: string, ip: string) {
		this.error = null;
		try {
			await httpClient.post('/api/addnode', { json: { nodename, ip } });
			await this.fetchNodes();
		} catch (err) {
			this.error = 'Failed to add node';
			console.error(err);
		}
	}

	public async deleteNode(nodename: string, authcode: string = '0') {
		this.error = null;
		try {
			await httpClient.post('/api/deletenode', { json: { node: nodename, authcode } });
			await this.fetchNodes();
		} catch (err) {
			this.error = 'Failed to delete node';
			console.error(err);
		}
	}
}

export const nodesStore = new NodesStore();
