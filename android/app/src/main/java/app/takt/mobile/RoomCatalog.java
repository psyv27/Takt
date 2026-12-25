package app.takt.mobile;

import java.text.Normalizer;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/** Only a projection of rows already authorized and returned by Accounts. No lookup/network access. */
final class RoomCatalog {
    enum Destination { COMMUNITY, TEXT, VOICE_VIEW, NONE }
    static final class Entry {
        final long id;final String name,kind,role;final boolean openable;
        private final String searchable;
        Entry(long id,String name,String kind,String role,boolean openable){
            if(id<=0||name==null||name.isEmpty()||
                    !("community".equals(kind)||"text".equals(kind)||"voice".equals(kind)))throw new IllegalArgumentException("catalog entry");
            this.id=id;this.name=name;this.kind=kind;this.role=role;this.openable=openable;searchable=normalize(name);
        }
        Destination destination(){
            if(!openable)return Destination.NONE;
            if("community".equals(kind))return Destination.COMMUNITY;
            if("text".equals(kind))return Destination.TEXT;
            return Destination.VOICE_VIEW; // room pane, never automatic media join
        }
        boolean voice(){return "voice".equals(kind);}
    }
    // Display strings/IDs remain exact; only the ephemeral search key is normalized.
    static String normalize(String value){
        if(value==null)return "";
        String text=Normalizer.normalize(value,Normalizer.Form.NFKC).toLowerCase(Locale.ROOT);
        StringBuilder out=new StringBuilder(text.length());boolean gap=false;
        for(int i=0;i<text.length();){
            int cp=text.codePointAt(i);i+=Character.charCount(cp);
            if(Character.isWhitespace(cp)||Character.isSpaceChar(cp)){if(out.length()>0)gap=true;continue;}
            if(gap){out.append(' ');gap=false;}out.appendCodePoint(cp);
        }
        return out.toString();
    }
    static List<Entry> filter(List<Entry> authorized,String query){
        String needle=normalize(query);List<Entry> result=new ArrayList<>();
        for(Entry e:authorized)if(e.searchable.contains(needle))result.add(e);
        return result;
    }
    /** Access conclusion comes from the full fresh catalog, not the filtered UI. */
    static boolean callAllowed(List<Entry> authorized,long channel){
        if(channel==0)return true;
        for(Entry e:authorized)if(e.id==channel&&e.voice()&&e.openable)return true;
        return false;
    }
    private RoomCatalog(){}
}
