//! MQTT session policy as pure functions (change `m2-mqtt-client`, design D3, D4, D8, D10).
//!
//! The firmware's MQTT task owns the socket, the buffers and the client library; every decision
//! that L1 can test lives here, with time and randomness injected:
//! - [`reconnect`]: the backoff, the upload yield and the CONNACK error classification (D3);
//! - [`announce`]: when the announcements are published and removed (`m3-mqtt-discovery` D5, D6);
//! - [`discovery`]: the entity table of Home Assistant and its announcements
//!   (`m3-mqtt-discovery` D3);
//! - [`dispatch`]: topic to quantity, the retained drop, the rev-tagged cell writes (D4);
//! - [`command`]: the admission of the commands and their refusals (`m3-mqtt-discovery` D4);
//! - [`publish`]: the topic table of the state, its values and the publication scheduler
//!   (`m3-mqtt-discovery` D2);
//! - [`resource`]: `installer/mqtt` and `installer/measurements`, their staging and documents (D3, D7);
//! - [`upload_yield`]: the upload's resume token and the upload memory count (D5, I9 to I11).
//!
//! Nothing here sends RAPI, queues a command, touches a setting or writes flash. A received message
//! can only update a reading, or become a [`command::Admitted`] that the MQTT task gives to the
//! command path of the HTTP API.
pub mod announce;
pub mod command;
pub mod discovery;
pub mod dispatch;
pub mod publish;
pub mod reconnect;
pub mod resource;
pub mod upload_yield;
