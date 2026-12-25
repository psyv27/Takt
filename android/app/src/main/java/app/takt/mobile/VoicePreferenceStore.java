package app.takt.mobile;

import android.content.Context;
import android.content.SharedPreferences;
import java.util.Map;

/** Main-thread only. Bounded account/origin profiles, no usernames, sessions, or raw hardware addresses. */
final class VoicePreferenceStore {
    private static final int MAX_PROFILES=24;
    private final SharedPreferences prefs;
    VoicePreferenceStore(Context context){prefs=context.getSharedPreferences("takt_voice_preferences_v1",Context.MODE_PRIVATE);}
    VoiceSettings load(String scope){
        try{return VoiceSettings.parse(prefs.getString("p"+scope,null));}
        catch(ClassCastException bad){return new VoiceSettings();}
    }
    void save(String scope,VoiceSettings settings){
        if(!scope.matches("[0-9a-f]{64}"))return;
        SharedPreferences.Editor e=prefs.edit().putString("p"+scope,settings.serialize()).putLong("t"+scope,System.currentTimeMillis());
        Map<String,?> all=prefs.getAll();
        int count=all.containsKey("p"+scope)?0:1;
        java.util.List<String> others=new java.util.ArrayList<>();
        for(String key:all.keySet())if(key.matches("p[0-9a-f]{64}")){
            count++;if(!key.equals("p"+scope))others.add(key.substring(1));
        }
        others.sort(java.util.Comparator.comparingLong(k->{Object t=all.get("t"+k);return t instanceof Long?(Long)t:0L;}));
        for(String old:others){if(count<=MAX_PROFILES)break;e.remove("p"+old).remove("t"+old);count--;}
        e.apply();
    }
}
