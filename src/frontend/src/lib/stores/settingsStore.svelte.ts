// pub(crate) enable_statistics_on_home_page: bool,
// pub(crate) enable_nodes_on_home_page: bool,

import { message } from "valibot";
import { httpClient } from "../utils/http";
import type { UserSettings } from "./usersStore.svelte";

    // pub(crate) toggled_default_buttons: bool,
    // pub(crate) status_type: String,
    // pub(crate) enabled_rcon: bool,
    // pub(crate) rcon_url: String,
    // pub(crate) rcon_password: String,
    // //pub(crate) driver: String,
    // pub(crate) filter: Filters,
    // pub(crate) file_system_driver: FileSystemDrivers,
    // pub(crate) enable_statistics_on_home_page: bool,
    // pub(crate) enable_nodes_on_home_page: bool,
    // pub(crate) console_entry_on_top: bool,
    // #[cfg_attr(any(feature = "full-stack", feature = "database"), sqlx(json))]
    // pub(crate) current_server: Server,

export type FilterTypes = "client" | "server" | "any";

export type FileSystemDriver = 
    | { kind: "tcp" }
    | { kind: "none" }

export type Filters = 
    | { kind: "alternating_line" }
    | { kind: "none" }
    | { kind: "terminal" }
    | { kind: "duplicates" }

export type FilterModifyStructure = { name: string } & Filters
export interface GlobalSettings {
    // show_server_console_running_dialog: string,
    // enable_statistics_on_home_page: boolean,
    // enable_nodes_on_home_page: boolean,
    // console_entry_on_top: boolean,
    force_sandbox: boolean,
    disable_custom_servers: boolean,
    file_system_driver: FileSystemDriver,
    filter: Filters,
    rcon_url: string,
    rcon_password: string
}
export interface EphemeralSettings {
    lock: boolean,
}

export interface LocalUserSettings {
    client_filter: Filters[],
}

export interface PersistentUserSettings {
    show_server_console_running_dialog: string,
    enable_statistics_on_home_page: boolean,
    enable_nodes_on_home_page: boolean,
    console_entry_on_top: boolean,
    status_type: string
}

export interface Settings extends GlobalSettings, EphemeralSettings, LocalUserSettings, PersistentUserSettings {}

const defaultSettings = (): Settings => ({
    show_server_console_running_dialog: "all",
    enable_statistics_on_home_page: false,
    enable_nodes_on_home_page: false,
    console_entry_on_top: false,
    force_sandbox: false,
    disable_custom_servers: false,
    file_system_driver: { kind: "none" },
    filter: { kind: "none" },
    rcon_url: "",
    rcon_password: "",
    lock: false,
    client_filter: [{ kind: "none" }],
    status_type: 'server-process'
});


export class SettingsStore {
	refreshSettings() {
		throw new Error('Method not implemented.');
	}
    public currentSettings = $state<Settings>(defaultSettings());
    public lastModifiedTimestamp = $state<string | null>(); 

    async init(){
    }

    public async loadGlobalSettings(): Promise<GlobalSettings | undefined> {
        try {
            const response = await httpClient
                .get('/api/getsettings')
                .json<GlobalSettings>();
            console.log("loading current settings");
            this.currentSettings = { ...this.currentSettings, ...response };
            return response;
        } catch (e) {
            console.error(e);
        }
    }

    public async changeSettings(settings: Settings){
        this.currentSettings = settings;
        this.lastModifiedTimestamp = new Date().toISOString();
    }

    public async changeUserSettings(settings: Partial<UserSettings>) {
        this.currentSettings = {
            ...this.currentSettings,
            ...settings
        };
    }

    // private getGlobalSettings(): GlobalSettings {
    //     const { lock, client_filter, ...global } = this.currentSettings;
    //     return global;
    // }


    public async getSettings(): Promise<Settings | undefined> {
        // return this.getGlobalSettings().then((global_settings) => {
        //     return { ...this.currentSettings, ...global_settings } as Settings;
        // });
        return this.currentSettings;
    }

    public getLastLocalModifiedTimestamp(): string | null {
        return this.lastModifiedTimestamp ?? null
    }

    private getBool(key: string, fallback = false): boolean {
        const v = localStorage.getItem(key);
        return v === null ? fallback : v === 'true';
    }


    public getUserSettingsLocally(): UserSettings {
        const client_filters = localStorage.getItem('client_filter');
        const console_entry = localStorage.getItem('enable_console_entry_on_top');
        const dialog = localStorage.getItem('show_server_console_running_dialog');
        const status_type = localStorage.getItem('status_type');

        return {
            client_filters: client_filters ? JSON.parse(client_filters) : [{ kind: "none" }],
            enable_stats_on_homepage: this.getBool('enable_stats_on_homepage'),
            enable_nodes_on_homepage: this.getBool('enable_nodes_on_homepage'),
            enable_console_entry_on: console_entry === 'bottom' ? 'bottom' : 'top',
            show_server_console_running_dialog: dialog ?? 'all',
            status_type: (status_type ?? 'server-process') as UserSettings['status_type'],
        };
    }

    public loadUserSettingsLocally() {
        let currentStoredSettings = this.getUserSettingsLocally();
        this.currentSettings.client_filter = currentStoredSettings.client_filters
        const settings_last_modified = localStorage.getItem('settings_last_modified');
        this.lastModifiedTimestamp = settings_last_modified;
        this.currentSettings.enable_statistics_on_home_page = currentStoredSettings.enable_stats_on_homepage;
        this.currentSettings.enable_nodes_on_home_page = currentStoredSettings.enable_nodes_on_homepage;
        this.currentSettings.console_entry_on_top = currentStoredSettings.enable_console_entry_on == "top";
        this.currentSettings.show_server_console_running_dialog = currentStoredSettings.show_server_console_running_dialog;
        this.currentSettings.status_type = currentStoredSettings.status_type;

    }
    public storeUserSettingsLocally(){
        localStorage.setItem('client_filter', JSON.stringify(this.currentSettings?.client_filter));
        localStorage.setItem('enable_stats_on_homepage', this.currentSettings?.enable_statistics_on_home_page ? "true" : "false");
        localStorage.setItem('enable_nodes_on_homepage', this.currentSettings?.enable_nodes_on_home_page ? "true" : "false");
        localStorage.setItem('enable_console_entry_on_top', this.currentSettings?.console_entry_on_top ? "top" : "bottom");
        localStorage.setItem('show_server_console_running_dialog', this.currentSettings?.show_server_console_running_dialog as string);
        localStorage.setItem('status_type', this.currentSettings?.status_type);
        if (this.lastModifiedTimestamp){
            localStorage.setItem('settings_last_modified', this.lastModifiedTimestamp);
        }
    }
    public async storeGlobalSettings(){
        try {
            const _ = await httpClient
                .post('/api/setsettings', {
                    json: {
                        message: {
                            force_sandbox: this.currentSettings.force_sandbox,
                            disable_custom_servers: this.currentSettings.disable_custom_servers,
                            file_system_driver: this.currentSettings.file_system_driver,
                            filter: this.currentSettings.filter,
                            rcon_url: this.currentSettings.rcon_url,
                            rcon_password: this.currentSettings.rcon_password
                        },
                        type: "",
                        authcode: ""
                    }
                });
            
        } catch (err) {
            console.error(err);
        } 
    }

    public filterType(filter: Filters): FilterTypes {
        if (filter.kind != "terminal" && filter.kind != "duplicates"){
            return "server"
        } else {
            return "client"
        }
    }
}