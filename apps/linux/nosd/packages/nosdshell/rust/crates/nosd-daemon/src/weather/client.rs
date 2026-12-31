//! Open-Meteo 与 IP 定位的最小阻塞 HTTP 客户端（ureq）。
//!
//! base URL 可注入，以便单元测试用本地 `TcpListener` 完全离线地覆盖
//! 地理编码、天气预报与 IP 定位三条链路。

use std::time::Duration;

use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Endpoints {
    pub geocoding: String,
    pub forecast: String,
    pub ip_locate: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            geocoding: "https://geocoding-api.open-meteo.com".to_owned(),
            forecast: "https://api.open-meteo.com".to_owned(),
            ip_locate: "https://ipwho.is".to_owned(),
        }
    }
}

impl Endpoints {
    pub fn geocode_url(&self, name: &str) -> String {
        format!(
            "{}/v1/search?count=1&language=en&format=json&name={}",
            self.geocoding.trim_end_matches('/'),
            encode_component(name)
        )
    }

    pub fn forecast_url(&self, latitude: &str, longitude: &str) -> String {
        format!(
            "{}/v1/forecast?latitude={latitude}&longitude={longitude}&current_weather=true&current=relativehumidity_2m,surface_pressure,is_day&daily=temperature_2m_max,temperature_2m_min,weathercode,sunset,sunrise&timezone=auto",
            self.forecast.trim_end_matches('/')
        )
    }

    pub fn ip_url(&self) -> String {
        format!("{}/", self.ip_locate.trim_end_matches('/'))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GeoHit {
    pub latitude: f64,
    pub longitude: f64,
    pub name: String,
    pub country: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IpLocation {
    pub latitude: f64,
    pub longitude: f64,
    pub city: String,
    pub country: String,
}

pub struct WeatherClient {
    endpoints: Endpoints,
    agent: ureq::Agent,
}

impl WeatherClient {
    pub fn new(endpoints: Endpoints, timeout: Duration) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .build()
            .into();
        Self { endpoints, agent }
    }

    pub fn endpoints(&self) -> &Endpoints {
        &self.endpoints
    }

    fn get_json(&self, url: &str) -> Result<Value, String> {
        let mut response = self
            .agent
            .get(url)
            .call()
            .map_err(|err| format!("HTTP request failed: {err}"))?;
        let status = response.status();
        if status != 200 {
            return Err(format!("HTTP status {status}"));
        }
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|err| format!("HTTP read failed: {err}"))?;
        serde_json::from_str::<Value>(&body).map_err(|err| format!("invalid JSON: {err}"))
    }

    pub fn geocode(&self, name: &str) -> Result<GeoHit, String> {
        let data = self.get_json(&self.endpoints.geocode_url(name))?;
        let hit = data
            .get("results")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .ok_or_else(|| "could not resolve location name".to_owned())?;
        let latitude = hit
            .get("latitude")
            .and_then(Value::as_f64)
            .ok_or_else(|| "geocoding response missing latitude".to_owned())?;
        let longitude = hit
            .get("longitude")
            .and_then(Value::as_f64)
            .ok_or_else(|| "geocoding response missing longitude".to_owned())?;
        let name = hit
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let country = hit
            .get("country")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        Ok(GeoHit {
            latitude,
            longitude,
            name,
            country,
        })
    }

    pub fn fetch_weather(&self, latitude: &str, longitude: &str) -> Result<Value, String> {
        let data = self.get_json(&self.endpoints.forecast_url(latitude, longitude))?;
        if data.get("latitude").is_none() || data.get("longitude").is_none() {
            return Err("Failed to parse weather data".to_owned());
        }
        Ok(data)
    }

    pub fn geolocate(&self) -> Result<IpLocation, String> {
        let data = self.get_json(&self.endpoints.ip_url())?;
        if data.get("success").and_then(Value::as_bool) == Some(false) {
            return Err("geolocate: no coordinates returned".to_owned());
        }
        let latitude = data
            .get("latitude")
            .and_then(Value::as_f64)
            .ok_or_else(|| "geolocate: no coordinates returned".to_owned())?;
        let longitude = data
            .get("longitude")
            .and_then(Value::as_f64)
            .ok_or_else(|| "geolocate: no coordinates returned".to_owned())?;
        let city = data
            .get("city")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let country = data
            .get("country")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        Ok(IpLocation {
            latitude,
            longitude,
            city,
            country,
        })
    }
}

/// JS `encodeURIComponent` 的等价实现（保留 A-Z a-z 0-9 - _ . ~）。
fn encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{byte:02X}"));
            }
        }
    }
    out
}
