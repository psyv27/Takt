package app.takt.mobile;

/** User-selected coordinates bound to the displayed stream and current armed grant. */
final class DesktopTarget {
    private long stream,grant;
    private int[] position;
    private boolean clicked;
    void bind(long streamId,long grantId){
        if(stream!=streamId||grant!=grantId){stream=streamId;grant=grantId;clear();}
    }
    void clear(){position=null;clicked=false;}
    boolean select(double x,double y,double vw,double vh,int iw,int ih){
        int[] pos=VisualImage.normalize(x,y,vw,vh,iw,ih);
        if(grant==0||pos==null){clear();return false;}
        if(position==null||position[0]!=pos[0]||position[1]!=pos[1])clicked=false;
        position=pos;return true;
    }
    boolean selected(){return position!=null;}
    boolean same(long sid,long gid){return grant!=0&&stream==sid&&grant==gid&&position!=null;}
    int x(){return position==null?-1:position[0];}
    int y(){return position==null?-1:position[1];}
    boolean clicked(){return clicked&&position!=null;}
    void leftClick(){if(position!=null)clicked=true;}
}
