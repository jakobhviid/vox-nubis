// The AI agents' tools with more than one account (check.py, `agent-accounts`): through the bridge's connection, every
// Read and Act tool about a conversation takes `account`, list_all_conversations and search_messages say they cover
// every account, and get_state names `accounts`. What each answer says of its account is checked by the core's tests.

import Foundation
import VoxCore

nonisolated(unsafe) var failures = 0
func expect(_ condition: Bool, _ what: String) {
    if !condition {
        failures += 1
        print("FAIL: \(what)")
    }
}

@main
struct AgentAccountsChecks {
    static func main() {
        let connection = McpConnection()
        _ = connection.handle(line: #"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","clientInfo":{"name":"check"}}}"#, on: true, interface: true, act: true, version: "0")
        let listed = connection.handle(line: #"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, on: true, interface: true, act: true, version: "0")
        guard let reply = listed.reply, let data = reply.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let result = object["result"] as? [String: Any], let tools = result["tools"] as? [[String: Any]] else {
            expect(false, "tools/list answers: \(listed)")
            exit(1)
        }
        func tool(_ name: String) -> [String: Any]? { tools.first { $0["name"] as? String == name } }
        for name in ["list_all_conversations", "read_messages", "search_messages", "list_threads", "read_thread", "list_participants", "list_shared_items", "send_message", "react", "mark_read"] {
            let properties = ((tool(name)?["inputSchema"] as? [String: Any])?["properties"] as? [String: Any]) ?? [:]
            expect(properties["account"] != nil, "\(name) takes account")
        }
        expect((tool("list_all_conversations")?["description"] as? String)?.contains("every account") == true, "list_all_conversations covers every account")
        expect((tool("get_state")?["description"] as? String)?.contains("accounts") == true, "get_state names the accounts")

        print(failures == 0 ? "agent-accounts: all passed" : "agent-accounts: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
