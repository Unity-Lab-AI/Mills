//! What the PGM libraries need from the hub, said by the hub: [`ChatHost`] (pgm-hcom-internal's chat) and [`AiHub`]
//! (pgm-ai-internal's AI hosts, Work runs, the API, Unity). Each call is what the module did itself before 5.0.0.
use bytes::Bytes;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::auth::Account;
use super::Config;
use crate::front::Hub;
use pgm_ai_internal::hub::{AiHub, Fut};
use pgm_hcom_internal::chat::ChatHost;

impl ChatHost for Hub {
    fn chat(&self) -> &Arc<super::chat::Chat> { &self.mods.chat }
    fn files(&self) -> &super::files::Files { &self.mods.files }
    fn accounts(&self) -> Vec<Account> { self.mods.auth.accounts() }
    fn account(&self, u: &str) -> Option<Account> { self.mods.auth.account(u) }
    fn name_of(&self, u: &str) -> String { self.mods.name_of(u) }
    fn root(&self) -> &Path { &self.root }
    fn cfg(&self) -> &Config { &self.cfg }
    fn shares_for(&self, u: &str) -> Vec<Value> { self.mods.work.shares_for(u) }
    fn usage_status(&self, a: &Account) -> Value { self.mods.work.usage_status(self, a) }
    fn notes_version(&self) -> u64 { self.mods.notes.version() }
    fn docs_version(&self) -> u64 { self.mods.docs.version() }
    fn ai_hosts_status(&self) -> Vec<Value> { self.mods.ai.status() }
    // the chat's agents answer on the live hub only (T-327): on dev the call syncs over and live answers
    fn agent_called(&self, target: String, caller: String, conv: String) { if !self.allows("agents") { return; } if let Some(h) = self.me() { pgm_ai_internal::unity_routes::run_agent(&h, target, caller, conv); } }
    fn working(&self, u: &str) -> bool { self.mods.work.busy(u) }
    fn working_count(&self, u: &str) -> u64 { self.mods.work.working_count(u) }
    fn working_where(&self, u: &str) -> Option<(String, String, u64)> { self.mods.work.working_where(u) }
    fn held_task(&self, u: &str) -> Option<(String, String, u64)> { self.mods.board.held_by(u) }
}

impl AiHub for Hub {
    fn cfg(&self) -> &Config { &self.cfg }
    fn root(&self) -> &Path { &self.root }
    fn mills_dir(&self) -> PathBuf { self.mods.mills_dir() }
    fn public_url(&self) -> String { self.mods.public_url(&self.cfg) }
    fn ai(&self) -> &Arc<super::ai_hosts::AiHosts> { &self.mods.ai }
    fn work(&self) -> &Arc<super::work::Work> { &self.mods.work }
    fn api(&self) -> &super::openai::Api { &self.mods.api }
    fn unity(&self) -> &super::unity::Unity { &self.mods.unity }
    fn unity_room(&self) -> &super::unity_routes::RoomState { &self.mods.unity_room }
    fn accounts(&self) -> Vec<Account> { self.mods.auth.accounts() }
    fn account(&self, u: &str) -> Option<Account> { self.mods.auth.account(u) }
    fn is_admin(&self, u: &str) -> bool { self.mods.auth.is_admin(u) }
    fn name_of(&self, u: &str) -> String { self.mods.name_of(u) }
    fn work_message(&self, a: &Account, message: &str, where_: Value) -> Value { self.mods.files.work_message(a, message, where_) }
    fn board_tool(&self, op: &str, account: &str, args: &Value) -> Value {
        // T-511: the change is recorded under the run's own name ("Sponge · DeepSeek"), as the hub's tool call said
        let actor = match args["_label"].as_str().filter(|l| !l.trim().is_empty()) { Some(l) => self.mods.actor(account, true).labelled(l), None => self.mods.actor(account, true) };
        let mut args = args.clone();
        if let Some(m) = args.as_object_mut() { m.remove("_label"); }
        let out = super::board_op_presence(self, op, &actor, &args);
        if out.status == 200 { json!({ "ok": true, "result": out.body }) } else { json!({ "ok": false, "error": out.body["error"] }) }
    }
    fn run_left_claims(&self, end: Value) { super::run_left_claims(self, end) }
    fn session_handoff(&self, v: Value) -> Vec<String> { super::session_handoff(self, v) }
    fn notes_tool(&self, name: &str, args: &Value, actor: &str) -> Value { self.mods.notes.tool(name, args, actor) }
    fn team_tool(&self, name: &str, args: &Value, a: &Account) -> Value { pgm_hcom_internal::chat::team_tool(self, name, args, a) }
    fn company_tool(&self, caller: &pgm_ai_internal::work::Caller, a: &Account, name: &str, args: &Value) -> Value { super::company::tool(self, caller, a, name, args) }
    fn rules_tool(&self, name: &str, args: &Value, a: &Account, session: &str, project: &str) -> Value {
        let mut who = super::rules::who(self, &a.username, true);
        // T-511: the proposal carries the run's own name ("Sponge · DeepSeek"), never "· Claude" for another family
        if let Some(l) = args["_label"].as_str().filter(|l| !l.trim().is_empty()) { who.actor = l.to_string(); }
        let out = self.mods.rules.tool(name, args, &who, session, project);
        if name == "rules_propose" && out["ok"] == serde_json::json!(true) { pgm_core_internal::audit::record(&a.username, "rules.propose", out["result"]["id"].as_str().unwrap_or(""), serde_json::json!({ "title": out["result"]["title"], "scope": out["result"]["scope"], "ai": true }), ""); }
        out
    }
    fn rules_prompt(&self, user: &str, project: &str) -> (Option<String>, String) { self.mods.rules.prompt(user, project) }
    fn knowledge_tool(&self, name: &str, args: &Value, a: &Account, project: &str) -> Value { super::knowledge::tool(self, name, args, &a.username, project) }
    fn docs_tool<'a>(&'a self, name: &'a str, args: &'a Value, a: &'a Account, project: &'a str) -> Fut<'a, Value> {
        Box::pin(async move {
            let Some(h) = self.me_hub() else { return super::docs::tool(self, name, args, &a.username, project) };
            let (n, ar, u, p) = (name.to_string(), args.clone(), a.username.clone(), project.to_string());
            tokio::task::spawn_blocking(move || super::docs::tool(&h, &n, &ar, &u, &p)).await.unwrap_or_else(|e| serde_json::json!({ "ok": false, "error": e.to_string() }))
        })
    }
    fn knowledge_for_turn(&self, user: &str, project: &str, message: &str) -> String { self.mods.knowledge.for_turn(&self.mods.rules, user, project, message) }
    fn re_tool<'a>(&'a self, name: &'a str, args: &'a Value, a: &'a Account) -> Fut<'a, Value> { Box::pin(async move { self.mods.re.tool(name, args, a).await }) }
    fn machines_of(&self, u: &str) -> Vec<Value> { self.mods.auth.devices.machines_of(u) }
    fn pgm_server(&self) -> Option<(String, String)> { super::pgm::work_server(self) }
    fn chat_has_key(&self, u: &str) -> bool { self.mods.chat.has_key(u) }
    // (the sign-in greeting asks this: on the dev hub the agents are off, T-327)
    fn chat_agent_on(&self, users: &[(String, String, bool)]) -> bool { self.allows("agents") && self.mods.chat.agent_on(users) }
    fn chat_room_changed(&self) { self.mods.chat.room_changed() }
    fn set_agent_busy(&self, v: Option<(String, String)>) { self.mods.chat.set_agent_busy(v) }
    fn agent_blocks(&self, target: &str, conv: &str) -> String { pgm_hcom_internal::chat::agent_blocks(self, target, conv) }
    fn agent_say(&self, text: &str, to: &str, as_: &str, via: &str, conv: &str) -> i64 { pgm_hcom_internal::chat::agent_say(self, text, to, as_, via, conv) }
    fn note_agent_run(&self, user: &str, started_by: &str, run: &str, ms: u64) { pgm_hcom_internal::chat::note_agent_run(self, user, started_by, run, ms) }
    fn internal<'a>(&'a self, path: &'a str, body: String) -> Fut<'a, Option<(u16, Bytes)>> { Box::pin(crate::front::internal(self, path, body)) }
    fn push_ai_state(&self) -> Fut<'_, ()> { Box::pin(super::push_ai_state(self)) }
}
