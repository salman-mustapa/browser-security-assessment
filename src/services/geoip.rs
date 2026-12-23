use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;

use maxminddb::{geoip2, Reader};

#[derive(Debug, Clone)]
pub struct IpNetworkInfo {
    pub network_type: String,
    pub asn: Option<i64>,
    pub org: Option<String>,
    pub country_code: Option<String>,
    pub country_name: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

#[derive(Clone, Default)]
pub struct GeoIpService {
    city_reader: Option<Arc<Reader<Vec<u8>>>>,
    asn_reader: Option<Arc<Reader<Vec<u8>>>>,
}

impl GeoIpService {
    pub fn load(city_path: Option<&Path>, asn_path: Option<&Path>) -> Self {
        let city_reader = city_path.and_then(|p| {
            if p.exists() {
                match Reader::open_readfile(p) {
                    Ok(reader) => {
                        tracing::info!(path = %p.display(), "Loaded offline GeoIP City MMDB");
                        Some(Arc::new(reader))
                    }
                    Err(err) => {
                        tracing::warn!(path = %p.display(), error = %err, "Failed to open GeoIP City MMDB");
                        None
                    }
                }
            } else {
                tracing::info!(path = %p.display(), "Optional GeoIP City MMDB not present; IP geo resolution will gracefully degrade");
                None
            }
        });

        let asn_reader = asn_path.and_then(|p| {
            if p.exists() {
                match Reader::open_readfile(p) {
                    Ok(reader) => {
                        tracing::info!(path = %p.display(), "Loaded offline GeoIP ASN MMDB");
                        Some(Arc::new(reader))
                    }
                    Err(err) => {
                        tracing::warn!(path = %p.display(), error = %err, "Failed to open GeoIP ASN MMDB");
                        None
                    }
                }
            } else {
                None
            }
        });

        Self {
            city_reader,
            asn_reader,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.city_reader.is_some() || self.asn_reader.is_some()
    }

    pub fn lookup(&self, ip_str: &str) -> IpNetworkInfo {
        let parsed: Option<IpAddr> = ip_str.trim().parse().ok();
        let Some(ip) = parsed else {
            return IpNetworkInfo {
                network_type: "unknown".to_string(),
                asn: None,
                org: None,
                country_code: None,
                country_name: None,
                region: None,
                city: None,
                latitude: None,
                longitude: None,
            };
        };

        let network_type = classify_ip(ip);
        let mut info = IpNetworkInfo {
            network_type: network_type.to_string(),
            asn: None,
            org: None,
            country_code: None,
            country_name: None,
            region: None,
            city: None,
            latitude: None,
            longitude: None,
        };

        if network_type != "public" {
            info.org = Some(match network_type {
                "loopback" => "Loopback Interface".to_string(),
                "private" => "Private / Internal Network".to_string(),
                _ => "Non-Public Network".to_string(),
            });
            return info;
        }

        if let Some(reader) = &self.asn_reader {
            if let Ok(asn_rec) = reader.lookup::<geoip2::Asn>(ip) {
                info.asn = asn_rec.autonomous_system_number.map(|n| n as i64);
                info.org = asn_rec
                    .autonomous_system_organization
                    .map(ToString::to_string);
            }
        }

        if let Some(reader) = &self.city_reader {
            if let Ok(city_rec) = reader.lookup::<geoip2::City>(ip) {
                if let Some(country) = city_rec.country {
                    info.country_code = country.iso_code.map(ToString::to_string);
                    info.country_name = country
                        .names
                        .and_then(|m| m.get("en").copied())
                        .map(ToString::to_string);
                }
                if let Some(subdivisions) = city_rec.subdivisions {
                    info.region = subdivisions
                        .first()
                        .and_then(|s| s.names.as_ref())
                        .and_then(|m| m.get("en").copied())
                        .map(ToString::to_string);
                }
                if let Some(city) = city_rec.city {
                    info.city = city
                        .names
                        .and_then(|m| m.get("en").copied())
                        .map(ToString::to_string);
                }
                if let Some(loc) = city_rec.location {
                    info.latitude = loc.latitude;
                    info.longitude = loc.longitude;
                }
            }
        }

        info
    }
}

fn classify_ip(ip: IpAddr) -> &'static str {
    match ip {
        IpAddr::V4(v4) => {
            if v4.is_loopback() {
                "loopback"
            } else if v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64)
            {
                // Includes RFC 1918 + RFC 6598 CGNAT / Tailscale 100.64.0.0/10
                "private"
            } else {
                "public"
            }
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                "loopback"
            } else if v6.is_unspecified()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
            {
                "private"
            } else {
                "public"
            }
        }
    }
}
