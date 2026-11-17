use std::process::Command;

#[test]
fn missing_database_url_explains_how_to_configure_it() {
    let directory = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_shinchoku"))
        .current_dir(directory.path())
        .env_remove("DATABASE_URL")
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Set DATABASE_URL"), "{stderr}");
    assert!(stderr.contains(".env"), "{stderr}");
}

#[test]
fn malformed_dotenv_reports_the_problem_without_exposing_values() {
    let directory = tempfile::tempdir().unwrap();
    let secret = "example-test-secret";
    std::fs::write(
        directory.path().join(".env"),
        format!("DATABASE_URL=\"{secret}\n"),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_shinchoku"))
        .current_dir(directory.path())
        .env_remove("DATABASE_URL")
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Could not parse .env"), "{stderr}");
    assert!(!stderr.contains(secret));
}
