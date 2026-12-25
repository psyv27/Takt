package app.takt.mobile;

import org.json.JSONObject;

/** Controller-side, room-scoped state only. No Android device input injection. */
final class DesktopControl {
    static final long PENDING_MS=16000,ARM_MS=12000,GRANT_MS=60000,FRAME_MS=2000;
    private static final String[] KEYS={"Enter","Tab","Backspace","Delete","Escape","ArrowUp","ArrowDown",
            "ArrowLeft","ArrowRight","Home","End","PageUp","PageDown"};
    long pendingStream,pendingOwner,requestId,pendingUntil;
    long stream,owner,grant,until,armUntil,sequence;
    private long lastMove=-1,lastAction=-1,lastText=-1,lastAny=-1;
    boolean armed;
    boolean busy(){return pendingStream!=0||grant!=0;}
    void begin(long streamId,long ownerId,long now){
        if(busy()||streamId<=0||ownerId<=0)throw new IllegalStateException();
        pendingStream=streamId;pendingOwner=ownerId;requestId=0;pendingUntil=now+PENDING_MS;
    }
    boolean pending(long sid,long rid,long now){
        if(pendingStream!=sid||pendingUntil<=now||rid==0||requestId!=0)return false;
        requestId=rid;return true;
    }
    boolean grant(long sid,long rid,long ownerId,long gid,long now){
        if(pendingStream!=sid||requestId!=rid||rid<=0||pendingOwner!=ownerId||pendingUntil<=now||gid==0)return false;
        clearPending();stream=sid;owner=ownerId;grant=gid;until=now+GRANT_MS;armUntil=now+ARM_MS;
        armed=false;sequence=0;lastMove=lastAction=lastText=lastAny=-1;return true;
    }
    boolean arm(long sid,long gid,long ownerId,long remaining,long now){
        if(grant==0||stream!=sid||grant!=gid||owner!=ownerId||armed||now>=armUntil||now>=until||
                remaining<1||remaining>60)return false;
        until=Math.min(until,now+remaining*1000);armed=true;return true;
    }
    boolean denied(long sid,long rid){
        if(sid!=pendingStream||rid!=requestId||rid<=0)return false;
        clearPending();return true;
    }
    boolean expiredPending(long now){return pendingStream!=0&&now>=pendingUntil;}
    boolean expiredGrant(long now){return grant!=0&&(now>=until||!armed&&now>=armUntil);}
    boolean permitted(long now){return grant!=0&&armed&&now<until;}
    int remaining(long now){
        if(grant==0)return 0;return (int)Math.max(0,(Math.min(until,armed?until:armUntil)-now+999)/1000);
    }
    void clearPending(){pendingStream=pendingOwner=requestId=pendingUntil=0;}
    void clear(){clearPending();stream=owner=grant=until=armUntil=sequence=0;armed=false;lastAny=lastMove=lastAction=lastText=-1;}
    boolean rate(String type,long now){
        if(lastAny>=0&&now-lastAny<25)return false;
        long last="move".equals(type)?lastMove:"text".equals(type)?lastText:lastAction;
        int period="move".equals(type)?40:"text".equals(type)?50:125;
        if(last>=0&&now-last<period)return false;
        lastAny=now;
        if("move".equals(type))lastMove=now;else if("text".equals(type))lastText=now;else lastAction=now;
        return true;
    }
    static boolean coordinate(int x,int y){return x>=0&&x<=65535&&y>=0&&y<=65535;}
    static boolean scalar(String value){
        if(value==null||value.isEmpty()||value.codePointCount(0,value.length())!=1)return false;
        int cp=value.codePointAt(0);
        if(!Character.isValidCodePoint(cp)||cp>=0xd800&&cp<=0xdfff)return false;
        switch(Character.getType(cp)){
            case Character.UPPERCASE_LETTER:case Character.LOWERCASE_LETTER:case Character.TITLECASE_LETTER:
            case Character.MODIFIER_LETTER:case Character.OTHER_LETTER:case Character.NON_SPACING_MARK:
            case Character.ENCLOSING_MARK:case Character.COMBINING_SPACING_MARK:case Character.DECIMAL_DIGIT_NUMBER:
            case Character.LETTER_NUMBER:case Character.OTHER_NUMBER:case Character.SPACE_SEPARATOR:
            case Character.DASH_PUNCTUATION:case Character.START_PUNCTUATION:case Character.END_PUNCTUATION:
            case Character.CONNECTOR_PUNCTUATION:case Character.OTHER_PUNCTUATION:
            case Character.INITIAL_QUOTE_PUNCTUATION:case Character.FINAL_QUOTE_PUNCTUATION:
            case Character.MATH_SYMBOL:case Character.CURRENCY_SYMBOL:case Character.MODIFIER_SYMBOL:case Character.OTHER_SYMBOL:
                return true;
            default:return false;
        }
    }
    static boolean key(String key){for(String k:KEYS)if(k.equals(key))return true;return false;}
    static JSONObject move(int x,int y){return coordinate(x,y)?Api.object("type","move","x",x,"y",y):null;}
    static JSONObject click(int x,int y,String button){
        return coordinate(x,y)&&("left".equals(button)||"right".equals(button))?Api.object("type","click","x",x,"y",y,"button",button):null;
    }
    static JSONObject scroll(int x,int y,int delta){
        return coordinate(x,y)&&delta!=0&&delta>=-3&&delta<=3?Api.object("type","scroll","x",x,"y",y,"delta",delta):null;
    }
    static JSONObject text(String value){return scalar(value)?Api.object("type","text","text",value):null;}
    static JSONObject keyboard(String value){return key(value)?Api.object("type","key","key",value):null;}
}
