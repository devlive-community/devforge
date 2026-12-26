//! The GraphQL plugin's process. The IDE starts it when a file the plugin reads is first opened.

use devforge_graphql_backend::GraphqlPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(GraphqlPlugin::default()) {
        eprintln!("devforge-graphql: {error}");
        std::process::exit(1);
    }
}
