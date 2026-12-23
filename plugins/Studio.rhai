fn on_chat(name, message) {
    if message.contains("http://") || message.contains("https://") { return ""; }
    message
}

fn on_block(name, x, y, z, block) {
    block == "air" || y < 100
}

// "this" is a private map for this plugin. A successful reload resets it.
fn on_change(name, x, y, z, block) {
    this.count = (this.count ?? 0) + 1;
}

fn cmd_edits(name, args) {
    "Studio edits: " + (this.count ?? 0)
}
