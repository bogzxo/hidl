#[path = "../test/session.rs"]
mod session;
fn main() -> session::Result<()> {
    let mut game = session::Session::new()?;
    session::compare(|view| game.tick(view))?;
    game.finish()
}
