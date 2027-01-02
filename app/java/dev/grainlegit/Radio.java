package dev.grainlegit;

import android.bluetooth.BluetoothAdapter;
import android.bluetooth.BluetoothDevice;
import android.bluetooth.BluetoothGatt;
import android.bluetooth.BluetoothGattCallback;
import android.bluetooth.BluetoothGattCharacteristic;
import android.bluetooth.BluetoothGattDescriptor;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/**
 * Passes on what happens over Bluetooth, and nothing else. It is the only Java in the app: Android
 * tells this only to a subclass, which native code cannot make. See app/src/android/bluetooth.rs.
 */
final class Radio extends BluetoothGattCallback implements BluetoothAdapter.LeScanCallback {
    /** The kind is the place of the method below. */
    static native void tell(int kind, int status, String id, byte[] data, BluetoothDevice device);

    /** Hears about devices with classic Bluetooth. */
    static final class Found extends BroadcastReceiver {
        @Override
        public void onReceive(Context context, Intent intent) {
            String extra = BluetoothDevice.EXTRA_DEVICE;
            tell(7, 0, null, null, intent.getParcelableExtra(extra, BluetoothDevice.class));
        }
    }

    @Override
    public void onLeScan(BluetoothDevice device, int strength, byte[] data) {
        tell(0, strength, null, data, device);
    }

    @Override
    public void onConnectionStateChange(BluetoothGatt gatt, int status, int state) {
        tell(1, state == 2 ? 0 : status == 0 ? -1 : status, null, null, null);
    }

    @Override
    public void onServicesDiscovered(BluetoothGatt gatt, int status) {
        tell(2, status, null, null, null);
    }

    @Override
    public void onCharacteristicWrite(BluetoothGatt gatt, BluetoothGattCharacteristic to, int status) {
        tell(3, status, to.getUuid().toString(), null, null);
    }

    @Override
    public void onDescriptorWrite(BluetoothGatt gatt, BluetoothGattDescriptor to, int status) {
        tell(4, status, to.getCharacteristic().getUuid().toString(), null, null);
    }

    @Override
    public void onCharacteristicChanged(BluetoothGatt gatt, BluetoothGattCharacteristic of, byte[] data) {
        tell(5, 0, of.getUuid().toString(), data, null);
    }

    @Override
    public void onCharacteristicRead(BluetoothGatt gatt, BluetoothGattCharacteristic of, byte[] data, int status) {
        tell(6, status, of.getUuid().toString(), data, null);
    }
}
