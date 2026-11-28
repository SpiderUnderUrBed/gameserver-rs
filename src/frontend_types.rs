use serde::{Deserialize, Serialize};

use crate::{ServerStatus, database::databasespec::{UserPerm, UserSettings, UserTimestamps}};



#[derive(Deserialize, Serialize)]
pub struct FrontendNodeCreateRequest {
    pub nodename: String,
    pub ip: String
}

#[derive(Deserialize)]
pub struct FrontendChangeNodeRequest {
    pub node_id: String,
}

#[derive(Deserialize)]
pub struct FrontendUserCreateRequest {
    pub password: String,
    pub user: String,
    pub user_perms: Vec<UserPerm>,
}

#[derive(serde::Serialize)]
pub struct FrontendUserResponse {
    pub(crate) username: String,
}

#[derive(serde::Serialize)]
pub struct FullFrontendUserResponse {
    pub username: String,
    pub user_perms: Vec<UserPerm>,
    pub settings: UserSettings,
    pub timestamps: UserTimestamps
}


#[derive(serde::Serialize)]
pub struct FrontendConsoleInfoResponse {
    pub console_active: bool,
    pub server_status: ServerStatus,
}