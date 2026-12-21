//! Developer utility: print raw discovery results from every backend.
//! Run with: cargo run -p a4l-engine --example probe

fn main() {
    let (alsa, info) = a4l_engine::alsa::discover();
    println!("ALSA available={} summary={} devices={}", info.available, info.summary, alsa.len());
    for d in &alsa {
        println!(
            "  {} | {} | {:?} | {:?} | in {} {:?} | out {} {:?} | rates {:?} | bufs {:?} | {}",
            d.id, d.name, d.kind, d.status, d.input_channels, d.input_sample_rates, d.output_channels, d.output_sample_rates, d.sample_rates, d.buffer_sizes, d.manufacturer.as_deref().unwrap_or("-")
        );
    }
    let (pw, pinfo, clock) = a4l_engine::pipewire::discover();
    println!("PIPEWIRE available={} summary={} devices={} clock={:?}", pinfo.available, pinfo.summary, pw.len(), clock);
    for d in &pw {
        println!(
            "  {} | {} | {:?} | {:?} | in {} {:?} [{}] | out {} {:?} [{}] | rates {:?} | bufs {:?} | default={} | in_node={:?} out_node={:?}",
            d.id, d.name, d.kind, d.status, d.input_channels, d.input_sample_rates, d.input_node.as_deref().unwrap_or("-"), d.output_channels, d.output_sample_rates, d.output_node.as_deref().unwrap_or("-"), d.sample_rates, d.buffer_sizes, d.is_default, d.input_node, d.output_node
        );
    }
    let (jack, jinfo) = a4l_engine::jack::discover();
    println!("JACK available={} summary={} devices={}", jinfo.available, jinfo.summary, jack.len());
    for d in &jack {
        println!("  {} | {} | in {} out {} | rates {:?} buffers {:?} | note: {:?}", d.id, d.name, d.input_channels, d.output_channels, d.sample_rates, d.buffer_sizes, d.note);
    }
}
