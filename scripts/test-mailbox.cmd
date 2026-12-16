@rem In the mailbox "Test" (or the one named): makes a test mail, moves it about, deletes it.
@if not "%~1"=="" set MAILSTASH_TEST_MAILBOX=%~1
@cd /d "%~dp0.."
cargo test -q --workspace real_mailbox -- --ignored --nocapture
@pause
