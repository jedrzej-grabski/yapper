mod config;
mod harvest;
mod paths;
mod store;

fn main() -> anyhow::Result<()> {
    let date = match std::env::args().nth(1) {
        Some(raw) => raw.parse()?,
        None => chrono::Local::now().date_naive(),
    };
    let digest = harvest::harvest_default(date)?;
    println!(
        "{} sessions, {} prompts, {} files scanned",
        digest.sessions.len(),
        digest.prompt_count(),
        digest.files_scanned
    );
    for session in &digest.sessions {
        println!(
            "\n{}  [{}]  {}",
            session.project,
            session.branch.as_deref().unwrap_or("-"),
            session.title.as_deref().unwrap_or("(untitled)")
        );
        for prompt in &session.prompts {
            println!("  › {prompt}");
        }
    }
    Ok(())
}
