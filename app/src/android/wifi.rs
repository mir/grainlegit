//! Joins the camera's own Wi-Fi, beside whatever else the phone is connected to.

use super::log;
use super::media::{Android, Java, object};
use grainlegit_camera::PORT;
use grainlegit_camera::bluetooth::Wifi;
use jni::JNIEnv;
use jni::objects::{GlobalRef, JObject, JObjectArray, JString};
use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, String>;

const MANAGER: &str = "android/net/ConnectivityManager";
const WIFI: i32 = 1;
/// Where cameras start their networks, in MHz: channels 1, 6 and 11.
const CHANNELS: [i32; 3] = [2437, 2412, 2462];
/// The camera takes a while to start its network, Android to notice it, and somebody to agree.
const PATIENCE: Duration = Duration::from_secs(90);

/// How long Android takes to look everywhere twice, which it does after its first short look.
const LOOK: Duration = Duration::from_secs(12);

fn manager<'a>(env: &mut JNIEnv<'a>, activity: &JObject) -> Java<JObject<'a>> {
    let service = env.new_string("connectivity")?;
    let signature = "(Ljava/lang/String;)Ljava/lang/Object;";
    env.call_method(
        activity,
        "getSystemService",
        signature,
        &[(&service).into()],
    )?
    .l()
}

/// The camera's network, which the whole app uses until this is dropped.
pub struct Joined {
    android: Android,
    callback: GlobalRef,
    pub camera: Option<SocketAddr>,
}

impl Drop for Joined {
    fn drop(&mut self) {
        let _ = self
            .android
            .call("leave the camera's Wi-Fi", |env, activity| {
                let manager = manager(env, activity)?;
                let none = JObject::null();
                let signature = "(Landroid/net/Network;)Z";
                env.call_method(
                    &manager,
                    "bindProcessToNetwork",
                    signature,
                    &[(&none).into()],
                )?;
                let signature = format!("(L{MANAGER}$NetworkCallback;)V");
                let callback = [(&self.callback).into()];
                env.call_method(&manager, "unregisterNetworkCallback", signature, &callback)?;
                Ok(())
            });
    }
}

/// The numbers of the phone's Wi-Fi networks, each with the network.
fn networks(android: &Android) -> Result<Vec<(i64, GlobalRef)>> {
    android.call("list networks", |env, activity| {
        let manager = manager(env, activity)?;
        let all = env.call_method(&manager, "getAllNetworks", "()[Landroid/net/Network;", &[])?;
        let all: JObjectArray = all.l()?.into();
        let mut found = Vec::new();
        for index in 0..env.get_array_length(&all)? {
            let network = env.get_object_array_element(&all, index)?;
            let signature = "(Landroid/net/Network;)Landroid/net/NetworkCapabilities;";
            let about = env
                .call_method(
                    &manager,
                    "getNetworkCapabilities",
                    signature,
                    &[(&network).into()],
                )?
                .l()?;
            if !about.is_null()
                && env
                    .call_method(&about, "hasTransport", "(I)Z", &[WIFI.into()])?
                    .z()?
            {
                let number = env
                    .call_method(&network, "getNetworkHandle", "()J", &[])?
                    .j()?;
                found.push((number, env.new_global_ref(network)?));
            }
        }
        Ok(found)
    })
}

/// Asks Android for the network. What it returns ends that.
fn request(android: &Android, wifi: &Wifi) -> Result<GlobalRef> {
    android.call("join the camera's Wi-Fi", |env, activity| {
        let builder = "android/net/wifi/WifiNetworkSpecifier$Builder";
        let specifier = env.new_object(builder, "()V", &[])?;
        for (set, value) in [
            ("setSsid", &wifi.name),
            ("setWpa2Passphrase", &wifi.password),
        ] {
            let value = env.new_string(value)?;
            let signature = format!("(Ljava/lang/String;)L{builder};");
            env.call_method(&specifier, set, signature, &[(&value).into()])?;
        }
        // Android looks there first, which takes a moment. Everywhere takes seconds.
        let channels = env.new_int_array(CHANNELS.len() as i32)?;
        env.set_int_array_region(&channels, 0, &CHANNELS)?;
        let signature = format!("([I)L{builder};");
        let value = [(&channels).into()];
        env.call_method(
            &specifier,
            "setPreferredChannelsFrequenciesMhz",
            signature,
            &value,
        )?;
        let specifier = object(
            env,
            &specifier,
            "build",
            "android/net/wifi/WifiNetworkSpecifier",
        )?;
        let builder = "android/net/NetworkRequest$Builder";
        let request = env.new_object(builder, "()V", &[])?;
        const INTERNET: i32 = 12;
        for (set, value) in [("addTransportType", WIFI), ("removeCapability", INTERNET)] {
            env.call_method(&request, set, format!("(I)L{builder};"), &[value.into()])?;
        }
        let signature = format!("(Landroid/net/NetworkSpecifier;)L{builder};");
        let value = [(&specifier).into()];
        env.call_method(&request, "setNetworkSpecifier", signature, &value)?;
        let request = object(env, &request, "build", "android/net/NetworkRequest")?;
        // This one can be made without a subclass. What it hears is of no use here.
        let class = format!("{MANAGER}$NetworkCallback");
        let callback = env.new_object(&class, "()V", &[])?;
        let manager = manager(env, activity)?;
        let signature = format!("(Landroid/net/NetworkRequest;L{class};I)V");
        let patience = PATIENCE.as_millis() as i32;
        let arguments = [(&request).into(), (&callback).into(), patience.into()];
        env.call_method(&manager, "requestNetwork", signature, &arguments)?;
        env.new_global_ref(callback)
    })
}

/// Asks Android for the camera's network, and waits for it. `stop` tells whether to give up, and
/// `elsewhere` whether the camera is on the present network after all. Then this returns None.
/// `known` is whether the phone joined this network before, so that Android does not ask anybody.
pub fn join(
    android: &Android,
    wifi: &Wifi,
    known: bool,
    stop: &dyn Fn() -> bool,
    elsewhere: &dyn Fn() -> bool,
) -> Result<Option<Joined>> {
    let start = Instant::now();
    let before: HashSet<i64> = networks(android)?.into_iter().map(|(id, _)| id).collect();
    let callback = request(android, wifi)?;
    // From here on, leaving undoes the request.
    let mut joined = Joined {
        android: android.clone(),
        callback,
        camera: None,
    };
    while start.elapsed() < PATIENCE && !stop() {
        let new = networks(android)?;
        let stays = before.iter().all(|old| new.iter().any(|(id, _)| id == old));
        let Some((_, network)) = new.into_iter().find(|(id, _)| !before.contains(id)) else {
            if stays && elsewhere() {
                return Ok(None);
            }
            // It leaves the present Wi-Fi as soon as it finds the camera's. Asking again would only
            // throw away what it finds.
            if known && stays && !before.is_empty() && start.elapsed() > LOOK {
                return Err("The camera's Wi-Fi is not there".into());
            }
            std::thread::sleep(Duration::from_millis(200));
            continue;
        };
        let address = android.call("use the camera's Wi-Fi", |env, activity| {
            let manager = manager(env, activity)?;
            let signature = "(Landroid/net/Network;)Landroid/net/LinkProperties;";
            let links = env
                .call_method(
                    &manager,
                    "getLinkProperties",
                    signature,
                    &[(&network).into()],
                )?
                .l()?;
            if links.is_null() {
                return Ok(None);
            }
            let address = object(env, &links, "getDhcpServerAddress", "java/net/Inet4Address")?;
            if address.is_null() {
                return Ok(None);
            }
            let text: JString = object(env, &address, "getHostAddress", "java/lang/String")?.into();
            let text = String::from(env.get_string(&text)?);
            let signature = "(Landroid/net/Network;)Z";
            let bound = env.call_method(
                &manager,
                "bindProcessToNetwork",
                signature,
                &[(&network).into()],
            )?;
            Ok(bound.z()?.then_some(text))
        })?;
        if let Some(address) = address.and_then(|text| text.parse().ok()) {
            log(&format!(
                "Wi-Fi: joined after {} ms",
                start.elapsed().as_millis()
            ));
            joined.camera = Some(SocketAddr::new(address, PORT));
            return Ok(Some(joined));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("The phone did not join the camera's Wi-Fi".into())
}
