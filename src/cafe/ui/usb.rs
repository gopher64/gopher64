//! USB (SummerCart64 link) is not available on the Wii U; only the type the core names remains.

#[derive(Clone, Debug)]
pub struct UsbData {
    pub data: Vec<u8>,
    pub data_type: u32,
    pub data_size: u32,
}

pub fn send_to_usb(_usb_tx: &tokio::sync::mpsc::UnboundedSender<UsbData>, _buffer: UsbData) {}
