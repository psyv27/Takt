package app.takt.mobile;

import org.json.JSONObject;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Map;
import javax.net.ssl.HttpsURLConnection;

// One instance per origin. Only the single network worker reads/writes its cookie.
final class Api {
    final String origin;
    private String cookie;
    Api(String origin) { this.origin = Protocol.origin(origin); }

    static final class Failure extends IOException {
        final int status;
        final String code;
        Failure(int status, String code) { this.status = status; this.code = code; }
    }

    static JSONObject object(Object... pairs) {
        JSONObject data = new JSONObject();
        try {
            for (int i = 0; i < pairs.length; i += 2) data.put((String)pairs[i], pairs[i+1]);
        } catch (org.json.JSONException ex) { throw new IllegalArgumentException(ex); }
        return data;
    }

    static final class MediaTicket {
        final String value; final int version;
        MediaTicket(String value,int version){this.value=value;this.version=version;}
    }
    // Negotiate before opening WSS or touching the device. Authentication,
    // rate limits and malformed replies must never cause a downgrade.
    interface TicketRequest {JSONObject call(String path,JSONObject body)throws Exception;}
    MediaTicket mediaTicket(String path) throws Exception {return mediaTicket(path,this::call);}
    static MediaTicket mediaTicket(String path,TicketRequest request) throws Exception {
        JSONObject result;
        try { result=request.call(path,object("version",2)); }
        catch(Failure failure) {
            if(failure.status!=400||!"invalid_request".equals(failure.code))throw failure;
            return parseMediaTicket(request.call(path,object()),1);
        }
        return parseMediaTicket(result,2);
    }
    MediaTicket visualTicket(String path)throws Exception{return visualTicket(path,this::call);}
    static MediaTicket visualTicket(String path,TicketRequest request)throws Exception {
        JSONObject result;
        try{result=request.call(path,object("version",3));}
        catch(Failure failure){
            if(failure.status!=400||!"invalid_request".equals(failure.code))throw failure;
            return mediaTicket(path,request);
        }
        return parseMediaTicket(result,3);
    }
    static MediaTicket parseMediaTicket(JSONObject result,int version) throws Exception {
        if(version<1||version>3||result.length()!=(version>=2?3:2)||
                VoiceWire.number(result,"expiresIn",15,15)!=15||
                (version>=2&&VoiceWire.number(result,"version",version,version)!=version))throw new IOException("ticket protocol");
        Object ticket=result.get("ticket");
        if(!(ticket instanceof String)||!((String)ticket).matches("[A-Za-z0-9_-]{43}"))throw new IOException("ticket protocol");
        return new MediaTicket((String)ticket,version);
    }
    byte[] avatar(long userId) throws Exception {
        if(userId<1||userId>VoiceWire.MAX_ID)throw new IllegalArgumentException();
        if(cookie==null)throw new Failure(401,"session");
        HttpsURLConnection c=(HttpsURLConnection)new URL(origin+"/api/profiles/"+userId+"/avatar").openConnection();
        try{
            c.setConnectTimeout(6000);c.setReadTimeout(10000);
            c.setInstanceFollowRedirects(false);c.setUseCaches(false);
            c.setRequestProperty("Accept","image/jpeg");
            c.setRequestProperty("Cookie",cookie);
            int code=c.getResponseCode();
            if(code==401)cookie=null;
            if(code!=200)throw new Failure(code,"avatar");
            String type=c.getContentType();
            if(type==null||!"image/jpeg".equalsIgnoreCase(type.split(";")[0].trim()))throw new IOException("avatar protocol");
            if(c.getContentLengthLong()>AvatarImage.MAX_JPEG)throw new IOException("avatar size");
            try(InputStream in=c.getInputStream()){return AvatarImage.checked(AvatarImage.read(in,AvatarImage.MAX_JPEG));}
        }finally{c.disconnect();}
    }
    JSONObject call(String path, JSONObject body) throws Exception {
        boolean auth = path.equals("login") || path.equals("register");
        if (!auth && cookie == null) throw new Failure(401, "session");
        HttpsURLConnection c = (HttpsURLConnection)new URL(origin + "/api/" + path).openConnection();
        try {
            c.setConnectTimeout(6000);
            c.setReadTimeout(10000);
            c.setInstanceFollowRedirects(false);
            c.setUseCaches(false);
            c.setRequestProperty("Accept", "application/json");
            if (!auth) c.setRequestProperty("Cookie", cookie);
            if (body != null) {
                c.setRequestMethod("POST");
                c.setDoOutput(true);
                c.setRequestProperty("Origin", origin);
                c.setRequestProperty("X-Takt", "1");
                c.setRequestProperty("Content-Type", "application/json");
                byte[] bytes = body.toString().getBytes(StandardCharsets.UTF_8);
                if (bytes.length > ("profile/avatar".equals(path) ? 45*1024 : 4096)) throw new Failure(413, "large");
                c.setFixedLengthStreamingMode(bytes.length);
                try (OutputStream out = c.getOutputStream()) { out.write(bytes); }
                finally { java.util.Arrays.fill(bytes, (byte)0); }
            }
            int status = c.getResponseCode();
            if (status == 401) cookie = null;
            if (status != 200 && (status < 400 || status > 599)) throw new IOException();
            String type = c.getContentType();
            if (type == null || !type.split(";")[0].trim().equalsIgnoreCase("application/json"))
                throw new Failure(status, "protocol");
            ByteArrayOutputStream data = new ByteArrayOutputStream();
            try (InputStream in = status == 200 ? c.getInputStream() : c.getErrorStream()) {
                if (in == null) throw new Failure(status,"empty");
                byte[] buffer = new byte[8192];
                int n;
                while ((n = in.read(buffer)) != -1) {
                    if (data.size() + n > 2 * 1024 * 1024) throw new IOException();
                    data.write(buffer,0,n);
                }
            }
            JSONObject result = new JSONObject(data.toString("UTF-8"));
            if (status != 200) throw new Failure(status, result.optString("error"));
            if (auth) {
                String header = null;
                for (Map.Entry<String,List<String>> entry : c.getHeaderFields().entrySet()) {
                    if (!"Set-Cookie".equalsIgnoreCase(entry.getKey())) continue;
                    if (header != null || entry.getValue().size() != 1) throw new IOException();
                    header = entry.getValue().get(0);
                }
                JSONObject user = result.getJSONObject("user");
                if (user.getLong("id") <= 0 || !user.getString("username").equalsIgnoreCase(body.getString("username"))
                        || (path.equals("register") && user.getBoolean("isOwner"))) throw new IOException();
                cookie = Protocol.cookie(header);
            }
            if (path.equals("logout")) {
                if (!result.getBoolean("ok")) throw new IOException();
                cookie = null;
            }
            return result;
        } finally { c.disconnect(); }
    }
}
