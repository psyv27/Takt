package app.takt.mobile;


/** Fixed bounds for the visual alpha. Inspect JPEG metadata before any bitmap allocation. */
final class VisualImage {
    static final int MAX_SIDE=960,MAX_AREA=518400,MAX_BYTES=48*1024,MAX_FPS=5;
    static boolean dimensions(int w,int h){return w>0&&h>0&&w<=MAX_SIDE&&h<=MAX_SIDE&&(long)w*h<=MAX_AREA;}
    static byte[] withoutMetadata(byte[] encoded){
        if(encoded==null||encoded.length<12||(encoded[0]&255)!=255||(encoded[1]&255)!=216)throw new IllegalArgumentException();
        java.io.ByteArrayOutputStream out=new java.io.ByteArrayOutputStream(encoded.length);
        out.write(255);out.write(216);int k=2;
        while(k<encoded.length-2){
            int start=k;if((encoded[k++]&255)!=255)throw new IllegalArgumentException();
            while(k<encoded.length&&(encoded[k]&255)==255)k++;
            if(k>=encoded.length-2)throw new IllegalArgumentException();
            int marker=encoded[k++]&255;
            if(marker==0xda){out.write(encoded,start,encoded.length-start);return out.toByteArray();}
            if(k+2>encoded.length)throw new IllegalArgumentException();
            int len=((encoded[k]&255)<<8)|(encoded[k+1]&255);
            if(len<2||k+len>encoded.length-2)throw new IllegalArgumentException();
            // Leave standard JFIF APP0 (no thumbnail), strip all application/comment metadata.
            boolean jfif=marker==0xe0&&len==16&&encoded[k+2]=='J'&&encoded[k+3]=='F'&&encoded[k+4]=='I'&&encoded[k+5]=='F'
                         &&encoded[k+6]==0&&encoded[k+14]==0&&encoded[k+15]==0;
            if((marker<0xe0||marker>0xef)&&marker!=0xfe||jfif)out.write(encoded,start,k+len-start);
            k+=len;
        }
        throw new IllegalArgumentException();
    }
    // Strict baseline SOF0 parser; no progressive JPEG or untrusted compressed allocation.
    static int[] jpegSize(byte[] data){
        if(data==null || data.length<12 || data.length>MAX_BYTES || (data[0]&255)!=255 || (data[1]&255)!=216 ||
                (data[data.length-2]&255)!=255 || (data[data.length-1]&255)!=217)throw new IllegalArgumentException();
        int k=2;int[] size=null;
        while(k<data.length-2){
            if((data[k++]&255)!=255)throw new IllegalArgumentException();
            while(k<data.length&&(data[k]&255)==255)k++;
            if(k>=data.length-1)throw new IllegalArgumentException();int marker=data[k++]&255;
            if(marker==0xda){
                if(size==null||k+2>data.length)throw new IllegalArgumentException();
                int len=((data[k]&255)<<8)|(data[k+1]&255);if(len<6||k+len>=data.length-2)throw new IllegalArgumentException();
                return size;
            }
            if(marker==0||marker==0xd8||marker==0xd9||marker>=0xd0&&marker<=0xd7||k+2>data.length)
                throw new IllegalArgumentException();
            int len=((data[k]&255)<<8)|(data[k+1]&255);
            if(len<2||k+len>data.length-2)throw new IllegalArgumentException();
            if(marker==0xfe||(marker>=0xe1&&marker<=0xef&&marker!=0xee))throw new IllegalArgumentException();
            if(marker>=0xc0&&marker<=0xcf&&marker!=0xc4&&marker!=0xc8&&marker!=0xcc){
                if(marker!=0xc0||size!=null||len<11||(data[k+2]&255)!=8)throw new IllegalArgumentException();
                int h=((data[k+3]&255)<<8)|(data[k+4]&255),w=((data[k+5]&255)<<8)|(data[k+6]&255);
                int n=data[k+7]&255;
                if((n!=1&&n!=3)||len!=8+3*n||!dimensions(w,h))throw new IllegalArgumentException();
                size=new int[]{w,h};
            }
            k+=len;
        }
        throw new IllegalArgumentException();
    }
    static void validate(byte[] jpeg,int w,int h){
        int[] actual=jpegSize(jpeg);if(actual[0]!=w||actual[1]!=h)throw new IllegalArgumentException();
    }
    static final class Frame {
        final long owner,stream,seq;final byte[] jpeg;
        Frame(long owner,long stream,long seq,byte[] jpeg){this.owner=owner;this.stream=stream;this.seq=seq;this.jpeg=jpeg;}
    }
    static int[] fit(int width,int height,int max){
        if(width<=0||height<=0||max<32||max>MAX_SIDE)throw new IllegalArgumentException();
        double scale=Math.min(1,Math.min((double)max/Math.max(width,height),Math.sqrt((double)MAX_AREA/(width*(double)height))));
        int w=Math.max(2,((int)(width*scale))&~1),h=Math.max(2,((int)(height*scale))&~1);
        if(!dimensions(w,h))throw new IllegalArgumentException();return new int[]{w,h};
    }
    static int[] normalize(double x,double y,double viewW,double viewH,int imageW,int imageH){
        if(!dimensions(imageW,imageH)||!Double.isFinite(x)||!Double.isFinite(y)||viewW<=0||viewH<=0)return null;
        double scale=Math.min(viewW/imageW,viewH/imageH),w=imageW*scale,h=imageH*scale;
        double left=(viewW-w)/2,top=(viewH-h)/2;
        if(x<left||x>left+w||y<top||y>top+h)return null;
        return new int[]{(int)Math.round((x-left)/w*65535),(int)Math.round((y-top)/h*65535)};
    }
    private VisualImage(){}
}
