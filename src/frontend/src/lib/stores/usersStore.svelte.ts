import { httpClient } from '../utils/http';
import type { Filters } from './settingsStore.svelte';

import * as v from 'valibot'

export interface UserPerm {
	perm: string,
	scope: string
}

export const UserSchema = v.object({
	username: v.string(),
	user_perms: v.array(
	v.object({
		perm: v.string(),
		scope: v.string()
	})
	),
	user_type: v.string()
});

export interface User extends v.InferOutput<typeof UserSchema> {}

export interface FullUser extends User {
	settings: UserSettings;
	timestamps: UserTimestamps;
}

export interface SyncableUserSettings {
	enable_stats_on_homepage: boolean;
	enable_nodes_on_homepage: boolean;
	enable_console_entry_on: string;
	show_server_console_running_dialog: string;
	status_type: 'server-process' | 'manual-click' | 'server-keyword' | 'node-status';
}

export interface UserSettings extends SyncableUserSettings {
	client_filters: Filters[];
}

export const defaultSyncableUserSettings = (): SyncableUserSettings => ({
	enable_stats_on_homepage: false,
	enable_nodes_on_homepage: false,
	enable_console_entry_on: 'top',
	show_server_console_running_dialog: 'all',
	status_type: 'server-process'
});

export interface UserTimestamps {
	settings_last_modified: null | string
}

export class UserStore {
	public users = $state<User[]>([]);
	public loading = $state(false);
	public error = $state<string | null>(null);

	public async fetchUsers() {
		this.loading = true;
		this.error = null;
		try {
			const response = await httpClient
				.get('/api/users')
				.json<{ list: User[] }>();
			this.users = response.list;
		} catch (err) {
			this.error = 'Failed to fetch users';
			console.error(err);
		} finally {
			this.loading = false;
		}
	}

	public async createUser(username: string, password: string, user_perms: UserPerm[]) {
		this.error = null;
		try {
			const payload = {
				password, user: username, user_perms
			};
			await httpClient.post('/api/createuser', { json: payload });
			await this.fetchUsers();
		} catch (err) {
			this.error = 'Failed to create user';
			console.error(err);
		}
	}

	public async editUser(username: string, password?: string, user_perms?: UserPerm[], settings?: UserSettings) {
		this.error = null;
		try {
			const payload = {
				element: {
					kind: 'User',
					data: { 
						password: password || '', 
						user: username, 
						user_perms: user_perms || [], 
						settings: settings ||  defaultSyncableUserSettings()
					},
				},
				jwt: '',
				require_auth: true
			};
			await httpClient.post('/api/edituser', { json: payload });
			await this.fetchUsers();
		} catch (err) {
			this.error = 'Failed to edit user';
			console.error(err);
		}
	}

	public async deleteUser(username: string) {
		this.error = null;
		try {
			const payload = {
				element: {
					kind: 'User',
					data: { password: '', user: username, user_perms: [] }
				},
				jwt: '',
				require_auth: true
			};
			await httpClient.post('/api/deleteuser', { json: payload });
			await this.fetchUsers();
		} catch (err) {
			this.error = 'Failed to delete user';
			console.error(err);
		}
	}

	public async getUser(username: string): Promise<User | null> {
		try {
			const response = await httpClient
				.post('/api/getuser', { json: { user: username } })
				.json<{ user_perms: UserPerm[], user_type: string }>();
			return { username, user_perms: response.user_perms, user_type: response.user_type };
		} catch (err) {
			console.error(err);
			return null;
		}
	}

	public async getOwnUser(): Promise<FullUser | undefined> {
		try {
			const response = await httpClient
				.get('/api/user/me/full')
				.json<FullUser>();
			return response;
		} catch (err) {
			console.error(err);
			return undefined;
		}
	}
}

export const userStore = new UserStore();
