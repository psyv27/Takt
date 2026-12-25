package app.takt.mobile;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** Audio platform-independent route match/availability model. */
final class VoiceRoute {
    static final class Device {
        final String key,label;
        final int id;
        final boolean selectable;
        Device(String key,String label,int id,boolean selectable){
            if(!VoiceSettings.validKey(key) || key.isEmpty() || id<=0)throw new IllegalArgumentException();
            this.key=key;this.label=label;this.id=id;this.selectable=selectable;
        }
    }
    static final class Snapshot {
        final String input,output,problem;
        Snapshot(String input,String output,String problem){this.input=input;this.output=output;this.problem=problem;}
        static final Snapshot EMPTY=new Snapshot("Системный / не используется","Системный / не используется","");
    }
    static Device find(List<Device> choices,String key) {
        if(VoiceSettings.SYSTEM.equals(key))return null;
        Device match=null;
        for(Device d:choices)if(d.key.equals(key)){
            if(match!=null || !d.selectable)return null; // no guessing between identical devices
            match=d;
        }
        return match;
    }
    static boolean usable(List<Device> choices,String key){return key.isEmpty() || find(choices,key)!=null;}
    static boolean routeConfirmed(String key,Device selected,int actualId){
        return key.isEmpty() || (selected!=null && actualId>0 && selected.id==actualId);
    }
    static boolean microphoneChanged(int previous,int actual){return previous>0 && actual!=previous;}
    static List<Device> disambiguate(List<Device> input){
        List<Device> result=new ArrayList<>();
        for(Device d:input){
            int count=0;for(Device p:input)if(p.key.equals(d.key))count++;
            result.add(new Device(d.key,d.label,d.id,d.selectable && count==1));
        }
        return Collections.unmodifiableList(result);
    }
}
