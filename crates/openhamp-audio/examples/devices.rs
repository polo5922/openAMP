//! Liste les périphériques et ce que leurs pilotes acceptent.
use cpal::traits::{DeviceTrait, HostTrait};
fn main() {
    for id in cpal::available_hosts() {
        println!("== {}", id.name());
        let Ok(host) = cpal::host_from_id(id) else { continue };
        let Ok(devices) = host.devices() else { continue };
        for d in devices {
            println!("- {d}");
            println!("    entrée : {:?}", d.default_input_config());
            println!("    sortie : {:?}", d.default_output_config());
        }
    }
}
