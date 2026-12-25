package app.takt.mobile;

import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.LinkedHashMap;
import java.util.Map;
import org.json.JSONArray;
import org.json.JSONObject;

/** Device keys and per-speaker gain are private, local preferences, never wire fields. */
final class VoiceSettings {
    static final int DEFAULT_GAIN=100, MAX_GAIN=200, MAX_PEOPLE=256;
    static final String SYSTEM="";
    static final class Level {
        final int gain;final boolean mute;
        Level(int gain,boolean mute){
            if(gain<0 || gain>MAX_GAIN)throw new IllegalArgumentException();
            this.gain=gain;this.mute=mute;
        }
        int effective(){return mute?0:gain;}
    }
    static final Level DEFAULT=new Level(DEFAULT_GAIN,false);
    private final LinkedHashMap<Long,Level> levels=new LinkedHashMap<>();
    private String input=SYSTEM,output=SYSTEM;
    static String digest(String text){
        try{
            byte[] data=MessageDigest.getInstance("SHA-256").digest(text.getBytes(StandardCharsets.UTF_8));
            StringBuilder b=new StringBuilder(64);
            final char[] hex="0123456789abcdef".toCharArray();
            for(byte x:data){b.append(hex[(x>>>4)&15]);b.append(hex[x&15]);}
            return b.toString();
        }catch(java.security.NoSuchAlgorithmException ex){throw new IllegalStateException(ex);}
    }
    static String scope(String origin,long id){
        if(id<=0 || id>VoiceWire.MAX_ID)throw new IllegalArgumentException();
        return digest(Protocol.origin(origin)+"\n"+id);
    }
    static boolean validKey(String key){return key!=null && (key.isEmpty()||key.matches("[0-9a-f]{64}"));}
    static String deviceKey(boolean input,int type,String address,String name){
        // The address (if supplied by Android) is never persisted or displayed.
        return digest((input?"in":"out")+"\n"+type+"\n"+address+"\n"+name);
    }
    synchronized String input(){return input;}
    synchronized String output(){return output;}
    synchronized void routes(String in,String out){
        if(!validKey(in)||!validKey(out))throw new IllegalArgumentException();
        input=in;output=out;
    }
    synchronized Level level(long id){Level l=levels.get(id);return l==null?DEFAULT:l;}
    synchronized void put(long id,int gain,boolean mute){
        if(id<=0 || id>VoiceWire.MAX_ID)throw new IllegalArgumentException();
        Level l=new Level(gain,mute);
        levels.remove(id);
        if(gain==DEFAULT_GAIN&&!mute)return;
        levels.put(id,l);
        if(levels.size()>MAX_PEOPLE)levels.remove(levels.keySet().iterator().next());
    }
    synchronized String serialize(){
        JSONArray rows=new JSONArray();
        for(Map.Entry<Long,Level> e:levels.entrySet())
            rows.put(Api.object("id",e.getKey(),"gain",e.getValue().gain,"mute",e.getValue().mute));
        return Api.object("input",input,"output",output,"levels",rows).toString();
    }
    static VoiceSettings parse(String serialized){
        VoiceSettings result=new VoiceSettings();
        if(serialized==null||serialized.length()>32768)return result;
        try{
            JSONObject j=new JSONObject(serialized);String in=j.getString("input"),out=j.getString("output");
            result.routes(in,out);
            JSONArray rows=j.getJSONArray("levels");if(rows.length()>MAX_PEOPLE)return new VoiceSettings();
            for(int i=0;i<rows.length();i++){
                JSONObject x=rows.getJSONObject(i);
                long id=VoiceWire.number(x,"id",1,VoiceWire.MAX_ID);
                int gain=(int)VoiceWire.number(x,"gain",0,MAX_GAIN);
                Object mute=x.get("mute");if(!(mute instanceof Boolean))return new VoiceSettings();
                result.put(id,gain,(Boolean)mute);
            }
            return result;
        }catch(Exception e){return new VoiceSettings();}
    }
}
