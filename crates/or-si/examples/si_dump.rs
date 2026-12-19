//! Prints the events of a SportIdent station: `cargo run -p or-si --example si_dump`.

fn main() {
    // What discovery sees, to tell "no station" from "a station that will not open".
    for port in serialport::available_ports().unwrap_or_default() {
        println!("port {} {:x?}", port.port_name, port.port_type);
    }
    let _si = or_si::spawn(|event| println!("{event:?}"));
    println!("Looking for a station. Press Enter to quit.");
    let _ = std::io::stdin().read_line(&mut String::new());
}
