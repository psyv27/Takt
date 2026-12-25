package app.takt.mobile;

import android.media.AudioDeviceInfo;
import android.media.AudioManager;
import android.os.Build;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** Public Android audio-routing APIs; does not scan Bluetooth or request adapter permissions. */
final class AndroidVoiceDevices {
    final List<VoiceRoute.Device> choices;
    private final Map<Integer,AudioDeviceInfo> nativeById;
    private final Map<Integer,AudioDeviceInfo> communication;
    private AndroidVoiceDevices(List<VoiceRoute.Device> choices,Map<Integer,AudioDeviceInfo> nativeById,Map<Integer,AudioDeviceInfo> communication){
        this.choices=VoiceRoute.disambiguate(choices);this.nativeById=nativeById;this.communication=communication;
    }
    static AndroidVoiceDevices enumerate(AudioManager manager,boolean input){
        Map<Integer,AudioDeviceInfo> devices=new HashMap<>();
        Map<Integer,AudioDeviceInfo> comm=new HashMap<>();
        List<VoiceRoute.Device> result=new ArrayList<>();
        if(!input && Build.VERSION.SDK_INT>=31)try{
            for(AudioDeviceInfo d:manager.getAvailableCommunicationDevices()){if(d.isSink()){comm.put(d.getId(),d);devices.put(d.getId(),d);}}
        }catch(RuntimeException ignored){/* A denied/unsupported platform remains system-only. */}
        try{
            for(AudioDeviceInfo d:manager.getDevices(input?AudioManager.GET_DEVICES_INPUTS:AudioManager.GET_DEVICES_OUTPUTS)){
                if(input?d.isSource():d.isSink())devices.put(d.getId(),d);
            }
        }catch(RuntimeException ignored){}
        for(AudioDeviceInfo d:devices.values()){
            int type=d.getType();String name=clean(String.valueOf(d.getProductName()));
            String address="";try{address=d.getAddress();}catch(RuntimeException ignored){}
            boolean ok=type!=AudioDeviceInfo.TYPE_UNKNOWN && type!=AudioDeviceInfo.TYPE_TELEPHONY
                    && type!=AudioDeviceInfo.TYPE_REMOTE_SUBMIX;
            if(Build.VERSION.SDK_INT>=31 && !input)ok&=comm.containsKey(d.getId());
            if(Build.VERSION.SDK_INT<31 && bluetooth(type))ok=false; // no global legacy SCO changes
            String label=title(type);
            if(!name.isEmpty()&&!label.equalsIgnoreCase(name))label+=" · "+name;
            if(d.getId()>0)result.add(new VoiceRoute.Device(VoiceSettings.deviceKey(input,type,address,name),label,d.getId(),ok));
        }
        result.sort(java.util.Comparator.comparing(d->d.label));
        return new AndroidVoiceDevices(result,devices,comm);
    }
    static String clean(String name){
        String s=name.replaceAll("[\\p{Cc}\\p{Cf}]","").trim();
        if(s.codePointCount(0,s.length())>50)s=s.substring(0,s.offsetByCodePoints(0,50));
        return s;
    }
    static boolean bluetooth(int t){
        return t==AudioDeviceInfo.TYPE_BLUETOOTH_A2DP||t==AudioDeviceInfo.TYPE_BLUETOOTH_SCO
                ||t==AudioDeviceInfo.TYPE_BLE_HEADSET||t==AudioDeviceInfo.TYPE_BLE_SPEAKER||t==AudioDeviceInfo.TYPE_BLE_BROADCAST
                ||t==AudioDeviceInfo.TYPE_HEARING_AID;
    }
    static String title(int t){
        switch(t){
            case AudioDeviceInfo.TYPE_BUILTIN_MIC:return "Встроенный микрофон";
            case AudioDeviceInfo.TYPE_BUILTIN_EARPIECE:return "Разговорный динамик";
            case AudioDeviceInfo.TYPE_BUILTIN_SPEAKER:
            case AudioDeviceInfo.TYPE_BUILTIN_SPEAKER_SAFE:return "Динамик";
            case AudioDeviceInfo.TYPE_WIRED_HEADSET:return "Проводная гарнитура";
            case AudioDeviceInfo.TYPE_WIRED_HEADPHONES:return "Наушники";
            case AudioDeviceInfo.TYPE_USB_DEVICE:case AudioDeviceInfo.TYPE_USB_HEADSET:case AudioDeviceInfo.TYPE_USB_ACCESSORY:return "USB-аудио";
            case AudioDeviceInfo.TYPE_BLUETOOTH_SCO:case AudioDeviceInfo.TYPE_BLUETOOTH_A2DP:
            case AudioDeviceInfo.TYPE_BLE_HEADSET:case AudioDeviceInfo.TYPE_BLE_SPEAKER:return "Bluetooth";
            case AudioDeviceInfo.TYPE_HEARING_AID:return "Слуховой аппарат";
            default:return "Аудиоустройство";
        }
    }
    AudioDeviceInfo nativeDevice(VoiceRoute.Device d){return d==null?null:nativeById.get(d.id);}
    AudioDeviceInfo communicationDevice(VoiceRoute.Device d){
        return d!=null?communication.get(d.id):null;
    }
    static String actual(AudioDeviceInfo d){
        if(d==null)return "Не подтверждено";
        String name=clean(String.valueOf(d.getProductName())),type=title(d.getType());
        return name.isEmpty()||type.equalsIgnoreCase(name)?type:type+" · "+name;
    }
}
