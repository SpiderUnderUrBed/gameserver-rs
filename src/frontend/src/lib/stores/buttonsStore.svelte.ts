import { resolve } from "chart.js/helpers";
import { httpClient } from "../utils/http";

export interface Button {
    name: string,
    link: string,
    type: string
}

// All essential buttons like integrations, backups, settings have been omitted for now, potentially they might be
// catagorized with a priority level
const defaultButtons = (): Button[] => ([
    {
        name: "Filebrowser",
        link: "filebrowser",
        type: ""
    },
    {
        name: "Statistics",
        link: "statistics",
        type: ""
    },
    {
        name: "Workflows",
        link: "workflows",
        type: ""
    },
    {
        name: "Backups",
        link: "backups",
        type: ""
    },
]);


export class ButtonsStore {
    public buttons: Button[] = $state(defaultButtons());

    public async loadButtons(): Promise<undefined> {
        const response = await httpClient
            .get('/api/buttons')
            .json<{ list: Button[] }>();
        
        this.buttons = response.list;
    }

    public async changeButton(name: string, link: string) {
        // this.buttons[this.buttons.findIndex(b => b.name == name)].type = link;

        await httpClient
            .post("/api/editbuttons", { 
                json: { 
                    kind: "Button", 
                    data: {
                        name,
                        link,
                        type: "custom"
                    }, 
                    authcode: "0" 
                }
            })
        this.loadButtons();
    }

    public async resetButtons(): Promise<undefined>{
        await httpClient
            .post('/api/buttonreset', {
                json: { type: "command", message: "reset", authcode: "0" }
            })

        this.loadButtons();
    }
    public async swapButtons(){
        await httpClient
            .post('/api/buttonreset', 
                {
                    json: { type: "command", message: "toggle", authcode: "0" }
                }
            )

        this.loadButtons();
    }
}

export const buttonsStore = new ButtonsStore();