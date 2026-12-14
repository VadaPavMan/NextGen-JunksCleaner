use core::ffi::CStr;
use core::mem::{MaybeUninit, size_of};
use core::ptr;
use jc_abi::{copy_cstr, network_model::*, types::*};
use junkscleaner_native::*;

#[test]
fn network_abi_validation_and_null_free_safety() {
    unsafe {
        // Null pointers rejected cleanly
        assert_eq!(
            jc_get_network_overview(ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );
        assert_eq!(
            jc_ping_host(ptr::null(), ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );
        assert_eq!(
            jc_trace_route(ptr::null(), ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );
        assert_eq!(
            jc_scan_lan_devices(ptr::null(), ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );
        assert_eq!(
            jc_probe_lan_ports(ptr::null(), ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );
        assert_eq!(
            jc_list_network_connections(ptr::null_mut()),
            JC_ERROR_INVALID_ARGUMENT
        );

        // Version mismatch rejected cleanly
        let mut bad_overview: jc_network_overview_t = MaybeUninit::zeroed().assume_init();
        bad_overview.struct_size = size_of::<jc_network_overview_t>() as u32;
        bad_overview.abi_version = 0xDEAD_BEEF;
        assert_eq!(
            jc_get_network_overview(&mut bad_overview),
            JC_ERROR_ABI_MISMATCH
        );

        let mut bad_conns: jc_net_connections_result_t = MaybeUninit::zeroed().assume_init();
        bad_conns.struct_size = size_of::<jc_net_connections_result_t>() as u32;
        bad_conns.abi_version = 0xDEAD_BEEF;
        assert_eq!(
            jc_list_network_connections(&mut bad_conns),
            JC_ERROR_ABI_MISMATCH
        );

        // Null free functions must be safe no-ops
        jc_free_network_overview(ptr::null_mut());
        jc_free_traceroute_result(ptr::null_mut());
        jc_free_lan_scan_result(ptr::null_mut());
        jc_free_port_probe_result(ptr::null_mut());
        jc_free_net_connections_result(ptr::null_mut());
    }
}

#[test]
fn network_overview_and_connections_return_valid_utf8() {
    unsafe {
        let mut overview: jc_network_overview_t = MaybeUninit::zeroed().assume_init();
        overview.struct_size = size_of::<jc_network_overview_t>() as u32;
        overview.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(jc_get_network_overview(&mut overview), JC_OK);

        let hostname = CStr::from_ptr(overview.hostname.as_ptr())
            .to_str()
            .expect("hostname must be valid UTF-8");
        assert!(!hostname.is_empty());

        if overview.adapter_count > 0 {
            assert!(!overview.adapters.is_null());
            let adapters =
                core::slice::from_raw_parts(overview.adapters, overview.adapter_count as usize);
            for adapter in adapters {
                let _ = CStr::from_ptr(adapter.name.as_ptr())
                    .to_str()
                    .expect("adapter name must be UTF-8");
                let _ = CStr::from_ptr(adapter.mac_address.as_ptr())
                    .to_str()
                    .expect("adapter MAC must be UTF-8");
                let _ = CStr::from_ptr(adapter.ipv4_address.as_ptr())
                    .to_str()
                    .expect("adapter IPv4 must be UTF-8");
            }
        }
        jc_free_network_overview(&mut overview);
        assert!(overview.adapters.is_null());
        assert_eq!(overview.adapter_count, 0);

        let mut conns: jc_net_connections_result_t = MaybeUninit::zeroed().assume_init();
        conns.struct_size = size_of::<jc_net_connections_result_t>() as u32;
        conns.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(jc_list_network_connections(&mut conns), JC_OK);

        if conns.connection_count > 0 {
            assert!(!conns.connections.is_null());
            let items =
                core::slice::from_raw_parts(conns.connections, conns.connection_count as usize);
            for entry in items.iter().take(25) {
                let proto = CStr::from_ptr(entry.protocol.as_ptr())
                    .to_str()
                    .expect("protocol must be UTF-8");
                assert!(!proto.is_empty());
                let _ = CStr::from_ptr(entry.process_name.as_ptr())
                    .to_str()
                    .expect("process_name must be UTF-8");
            }
        }
        jc_free_net_connections_result(&mut conns);
        assert!(conns.connections.is_null());
        assert_eq!(conns.connection_count, 0);
    }
}

#[test]
fn ping_loopback_and_port_probe_local_only_guard() {
    unsafe {
        // Empty host rejected
        let mut bad_ping_opts: jc_ping_options_t = MaybeUninit::zeroed().assume_init();
        bad_ping_opts.struct_size = size_of::<jc_ping_options_t>() as u32;
        bad_ping_opts.abi_version = JC_CURRENT_ABI_VERSION;
        bad_ping_opts.count = 1;
        bad_ping_opts.timeout_ms = 500;
        let mut bad_ping_res: jc_ping_result_t = MaybeUninit::zeroed().assume_init();
        bad_ping_res.struct_size = size_of::<jc_ping_result_t>() as u32;
        bad_ping_res.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(
            jc_ping_host(&bad_ping_opts, &mut bad_ping_res),
            JC_ERROR_INVALID_ARGUMENT
        );

        // Valid loopback ping
        let mut ping_opts: jc_ping_options_t = MaybeUninit::zeroed().assume_init();
        ping_opts.struct_size = size_of::<jc_ping_options_t>() as u32;
        ping_opts.abi_version = JC_CURRENT_ABI_VERSION;
        ping_opts.count = 2;
        ping_opts.timeout_ms = 1000;
        copy_cstr(&mut ping_opts.host, "127.0.0.1");

        let mut ping_res: jc_ping_result_t = MaybeUninit::zeroed().assume_init();
        ping_res.struct_size = size_of::<jc_ping_result_t>() as u32;
        ping_res.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(jc_ping_host(&ping_opts, &mut ping_res), JC_OK);
        assert_eq!(ping_res.probes_sent, 2);
        let resolved = CStr::from_ptr(ping_res.resolved_ip.as_ptr())
            .to_str()
            .unwrap();
        assert_eq!(resolved, "127.0.0.1");

        // Port probe MUST reject public IPv4 addresses (authorization / safety guard)
        for blocked_ip in ["1.1.1.1", "8.8.8.8", "93.184.216.34"] {
            let mut probe_opts: jc_port_probe_options_t = MaybeUninit::zeroed().assume_init();
            probe_opts.struct_size = size_of::<jc_port_probe_options_t>() as u32;
            probe_opts.abi_version = JC_CURRENT_ABI_VERSION;
            probe_opts.timeout_ms = 150;
            copy_cstr(&mut probe_opts.target_ip, blocked_ip);

            let mut probe_res: jc_port_probe_result_t = MaybeUninit::zeroed().assume_init();
            probe_res.struct_size = size_of::<jc_port_probe_result_t>() as u32;
            probe_res.abi_version = JC_CURRENT_ABI_VERSION;
            assert_eq!(
                jc_probe_lan_ports(&probe_opts, &mut probe_res),
                JC_ERROR_INVALID_ARGUMENT,
                "Public IP {blocked_ip} must be blocked from port probing"
            );
        }

        // Loopback custom port probe: bind an ephemeral localhost listener and verify detection
        let listener =
            std::net::TcpListener::bind("127.0.0.1:0").expect("must bind localhost ephemeral port");
        let bound_port = listener.local_addr().unwrap().port();
        let closed_listener =
            std::net::TcpListener::bind("127.0.0.1:0").expect("must allocate free closed port");
        let closed_port = closed_listener.local_addr().unwrap().port();
        drop(closed_listener);
        let custom_ports: [u16; 2] = [bound_port, closed_port];
        let mut local_opts: jc_port_probe_options_t = MaybeUninit::zeroed().assume_init();
        local_opts.struct_size = size_of::<jc_port_probe_options_t>() as u32;
        local_opts.abi_version = JC_CURRENT_ABI_VERSION;
        local_opts.timeout_ms = 200;
        local_opts.custom_port_count = custom_ports.len() as u32;
        local_opts.custom_ports = custom_ports.as_ptr();
        copy_cstr(&mut local_opts.target_ip, "127.0.0.1");

        let mut local_res: jc_port_probe_result_t = MaybeUninit::zeroed().assume_init();
        local_res.struct_size = size_of::<jc_port_probe_result_t>() as u32;
        local_res.abi_version = JC_CURRENT_ABI_VERSION;
        assert_eq!(jc_probe_lan_ports(&local_opts, &mut local_res), JC_OK);
        assert_eq!(local_res.open_count, 1);
        assert_eq!(local_res.entry_count, 1);
        let entries =
            core::slice::from_raw_parts(local_res.entries, local_res.entry_count as usize);
        assert!(
            entries
                .iter()
                .any(|e| e.port == bound_port as u32 && e.state == JC_PORT_OPEN)
        );
        drop(listener);
        jc_free_port_probe_result(&mut local_res);
        assert!(local_res.entries.is_null());
        assert_eq!(local_res.entry_count, 0);
    }
}
