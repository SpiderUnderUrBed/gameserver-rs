use serde::{Deserialize, Serialize};

use crate::{ServerStatus, database::databasespec::{Button, Node, Server, UserPerm, UserSettings, UserTimestamps}, transport::node_transport_spec::SrcAndDest};
use crate::UserType;


#[derive(Deserialize, Serialize)]
pub struct FrontendNodeCreateRequest {
    pub nodename: String,
    pub ip: String
}

#[derive(Deserialize)]
pub struct FrontendChangeNodeRequest {
    pub node_id: String,
}


#[derive(Deserialize, Serialize)]
pub struct FrontendUserCreateRequest {
    pub password: String,
    pub user: String,
    pub user_perms: Vec<UserPerm>,
}

#[derive(serde::Serialize)]
pub struct FrontendUserResponse {
    pub(crate) username: String,
}

#[derive(Deserialize, Serialize)]
pub struct BasicFrontendUser {
    pub user: String,
    pub user_perms: Vec<UserPerm>,
    pub user_type: UserType
}

#[derive(Serialize)]
pub struct FrontendUserListResponse {
    pub(crate) list: Vec<BasicFrontendUser>
}

#[derive(Serialize)]
pub struct FrontendServerListResponse {
    pub list: Vec<Server>
}

#[derive(Serialize)]
pub struct FrontendButtonsListResponse {
    pub list: Vec<Button>
}

#[derive(Serialize)]
pub struct FrontendNodeListResponse {
    pub list: Vec<Node>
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

#[derive(Deserialize)]
pub struct FrontendSrcAndDest {
    #[serde(flatten)]
    pub common: SrcAndDest
}