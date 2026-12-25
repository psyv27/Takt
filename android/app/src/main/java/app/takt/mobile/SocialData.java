package app.takt.mobile;

import org.json.JSONArray;
import org.json.JSONObject;
import org.json.JSONException;
import java.util.*;

/** Typed wire validation; all routes are scoped to a real positive ID and the current TLS session. */
final class SocialData {
    static final int CONTACT_MAX=200, CONVERSATION_MAX=300, PAGE=50, HISTORY_MAX=500;
    static boolean username(String s){return s!=null&&s.matches("[A-Za-z0-9_]{3,32}");}
    static long id(JSONObject j,String field)throws JSONException{return VoiceWire.number(j,field,1,VoiceWire.MAX_ID);}
    static String string(JSONObject j,String key,int max)throws JSONException{
        Object raw=j.get(key);
        if(!(raw instanceof String))throw new JSONException(key);
        String s=(String)raw;
        if(s.codePointCount(0,s.length())>max)throw new JSONException(key);
        return s;
    }
    static boolean bool(JSONObject j,String field)throws JSONException{
        Object value=j.get(field);if(!(value instanceof Boolean))throw new JSONException(field);return (Boolean)value;
    }
    static String user(JSONObject j)throws JSONException{
        String value=string(j,"username",32);if(!username(value))throw new JSONException("username");return value;
    }
    static String relation(JSONObject j)throws JSONException{
        String value=string(j,"relation",12);
        if(!Arrays.asList("none","incoming","outgoing","friend","blocked").contains(value))throw new JSONException("relation");
        return value;
    }
    static boolean validProfileText(String s,int max){
        if(s==null||s.codePointCount(0,s.length())>max)return false;
        for(int i=0;i<s.length();){
            int cp=s.codePointAt(i);i+=Character.charCount(cp);
            int category=Character.getType(cp);
            if(category==Character.CONTROL||category==Character.SURROGATE||cp==0x061c||cp==0x200e||cp==0x200f||
                    cp>=0x2028&&cp<=0x202e||cp>=0x2066&&cp<=0x2069)return false;
        }
        return true;
    }
    static String profileText(JSONObject j,String field,int max)throws JSONException{
        String s=string(j,field,max);if(!validProfileText(s,max))throw new JSONException(field);return s;
    }
    static final class Profile {
        final long id,version;final String username,displayName,about;final boolean avatar;
        Profile(JSONObject j)throws JSONException{
            id=SocialData.id(j,"userId");username=user(j);String name=profileText(j,"displayName",64);
            displayName=name.isEmpty()?username:name;about=profileText(j,"about",160);
            avatar=bool(j,"hasAvatar");version=VoiceWire.number(j,"avatarVersion",0,VoiceWire.MAX_ID);
            if(avatar&&version==0)throw new JSONException("avatar");
        }
    }
    static Profile profile(JSONObject result,long wanted)throws JSONException{
        Profile p=new Profile(result.getJSONObject("profile"));
        if(p.id!=wanted)throw new JSONException("profile id");return p;
    }
    static final class Contact {
        final long id;final String username,relation;final Profile profile;
        Contact(JSONObject j,boolean full)throws JSONException{
            id=SocialData.id(j,"userId");username=user(j);relation=SocialData.relation(j);
            profile=full?new Profile(j):null;
        }
        String name(){return profile==null?username:profile.displayName;}
    }
    static Contact lookup(JSONObject reply,String requested,long self)throws JSONException{
        Contact c=new Contact(reply.getJSONObject("contact"),false);
        if(c.id==self||!c.username.equalsIgnoreCase(requested))throw new JSONException("contact");return c;
    }
    static List<Contact> contacts(JSONObject reply,long self)throws JSONException{
        JSONArray a=reply.getJSONArray("contacts");if(a.length()>CONTACT_MAX)throw new JSONException("contacts");
        ArrayList<Contact> result=new ArrayList<>();Set<Long> seen=new HashSet<>();
        for(int i=0;i<a.length();i++){
            Contact c=new Contact(a.getJSONObject(i),true);
            if(c.id==self||!seen.add(c.id)||c.relation.equals("none"))throw new JSONException("contact");
            result.add(c);
        }return result;
    }
    static final class Conversation {
        final long id,last,updated;final String username,relation;final boolean canSend,hasMessages;
        Conversation(JSONObject j)throws JSONException{
            id=SocialData.id(j,"userId");username=user(j);relation=SocialData.relation(j);
            canSend=bool(j,"canSend");hasMessages=bool(j,"hasMessages");
            last=VoiceWire.number(j,"lastMessageId",0,VoiceWire.MAX_ID);updated=VoiceWire.number(j,"updatedAt",0,253402300799L);
            if(canSend&&!relation.equals("friend")||hasMessages!=(last>0))throw new JSONException("conversation");
        }
    }
    static List<Conversation> conversations(JSONObject reply,long self)throws JSONException{
        JSONArray a=reply.getJSONArray("conversations");if(a.length()>CONVERSATION_MAX)throw new JSONException("conversations");
        ArrayList<Conversation> out=new ArrayList<>();Set<Long> seen=new HashSet<>();
        for(int i=0;i<a.length();i++){Conversation c=new Conversation(a.getJSONObject(i));
            if(c.id==self||!seen.add(c.id))throw new JSONException("conversation");
            out.add(c);
        }return out;
    }
    static final class Message {
        final long id,sender,created;final String username,text;
        Message(JSONObject j,long self,long peer)throws JSONException{
            id=SocialData.id(j,"id");sender=SocialData.id(j,"senderId");username=user(j);
            created=VoiceWire.number(j,"createdAt",0,253402300799L);text=string(j,"text",500);
            if((sender!=self&&sender!=peer)||!Protocol.validText(text))throw new JSONException("message");
        }
    }
    static final class History {
        final boolean canSend,more;final List<Message> messages;
        History(JSONObject j,long self,long peer,long before)throws JSONException{
            if(id(j,"peerId")!=peer)throw new JSONException("peer");
            canSend=bool(j,"canSend");more=bool(j,"hasMore");
            JSONArray a=j.getJSONArray("messages");if(a.length()>PAGE)throw new JSONException("page");
            ArrayList<Message> data=new ArrayList<>();long prev=0;
            for(int i=0;i<a.length();i++){Message m=new Message(a.getJSONObject(i),self,peer);
                if(m.id<=prev||(before!=0&&m.id>=before))throw new JSONException("order");
                data.add(m);prev=m.id;
            }
            if(more&&data.isEmpty())throw new JSONException("empty page");
            messages=Collections.unmodifiableList(data);
        }
    }
    static Message sent(JSONObject j,long self,long peer,String text)throws JSONException{
        if(id(j,"peerId")!=peer)throw new JSONException("peer");
        Message m=new Message(j.getJSONObject("message"),self,peer);
        if(m.sender!=self||!m.text.equals(text))throw new JSONException("message sent");
        return m;
    }
    static String path(long peer,long before){
        if(peer<=0||peer>VoiceWire.MAX_ID||before<0||before>VoiceWire.MAX_ID)throw new IllegalArgumentException();
        return "dms/"+peer+"/messages"+(before==0?"":"/before/"+before);
    }
    /** Keep one bounded in-memory window. Older pages can be loaded again after navigation. */
    static final class Window {
        final TreeMap<Long,Message> rows=new TreeMap<>();
        boolean canSend,more,initialized;
        boolean add(History page,boolean older){
            boolean changed=!initialized||canSend!=page.canSend;
            canSend=page.canSend;
            if(!older&&!rows.isEmpty()&&(page.messages.isEmpty()||page.messages.get(0).id>rows.lastKey())){
                rows.clear();changed=true;
            }
            if(!initialized||older||rows.isEmpty())more=page.more;
            initialized=true;
            for(Message m:page.messages){if(rows.putIfAbsent(m.id,m)==null)changed=true;}
            while(rows.size()>HISTORY_MAX){if(older)rows.pollLastEntry();else{rows.pollFirstEntry();more=true;}changed=true;}
            return changed;
        }
        long first(){return rows.isEmpty()?0:rows.firstKey();}
    }
    private SocialData(){}
}
