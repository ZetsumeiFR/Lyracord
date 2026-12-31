fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let module = std::fs::read(args.next().ok_or("missing input")?)?;
    let component = wit_component::ComponentEncoder::default()
        .module(&module)?
        .validate(true)
        .encode()?;
    std::fs::write(args.next().ok_or("missing output")?, component)?;
    Ok(())
}
