// Functions prefixed cmd_ are registered automatically on launch and reload.
fn cmd_hello(name, args) {
    if args == "" { "§bHello, " + name + "!" }
    else { "§b" + name + " says hello to " + args }
}

fn cmd_rules(name, args) {
    "§6Respect other builders. Keep builds below Y=100. Use /sethome to mark your plot."
}

fn on_join(name) { "§bWelcome to RustMc, " + name + "! §f/help | /rules" }
fn on_quit(name) { "§7" + name + " left the studio." }
